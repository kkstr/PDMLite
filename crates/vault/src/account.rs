//! Usernames and passwords. Signing in with them makes a key for one computer, and that key is
//! what the computer keeps. The passwords themselves are never stored.

use argon2::{Argon2, PasswordHasher, PasswordVerifier};

use crate::error::{Error, Result};
use crate::{Actor, Vault};

pub const MIN_PASSWORD: usize = 8;
/// Far more than a password manager makes, and little enough to hash quickly.
const MAX_PASSWORD_BYTES: usize = 1000;
const MAX_NAME: usize = 64;

/// What signing in gives a computer.
pub struct SignedIn {
    pub key: String,
    pub actor: Actor,
}

/// For the names of users, computers, groups, variables and states, which are shown in the history
/// and in lists.
pub(crate) fn plain_name(name: &str) -> bool {
    !name.is_empty()
        && name.trim() == name
        && name.chars().count() <= MAX_NAME
        && !name.chars().any(char::is_control)
}

/// Refuses a password that is too short or too long, and hashes the rest.
pub(crate) fn hash_new(password: &str) -> Result<String> {
    if password.chars().count() < MIN_PASSWORD || password.len() > MAX_PASSWORD_BYTES {
        return Err(Error::BadPassword);
    }
    hash(password)
}

fn hash(password: &str) -> Result<String> {
    let hashed = Argon2::default().hash_password(password.as_bytes());
    Ok(hashed.map_err(|_| Error::Hashing)?.to_string())
}

fn verify(password: &str, stored: &str) -> bool {
    Argon2::default()
        .verify_password(password.as_bytes(), stored)
        .is_ok()
}

impl Vault {
    /// Makes a key for a computer. A wrong username, a wrong password and a disabled user are
    /// refused alike, and after the same work.
    pub fn sign_in(
        &self,
        username: &str,
        password: &str,
        computer: &str,
        can_write: bool,
    ) -> Result<SignedIn> {
        if password.len() > MAX_PASSWORD_BYTES {
            return Err(Error::SignInRefused);
        }
        let Some(login) = self.db.read(|tx| tx.login(username))? else {
            hash(password)?;
            return Err(Error::SignInRefused);
        };
        if !verify(password, &login.password_hash) || !login.enabled {
            return Err(Error::SignInRefused);
        }
        if !plain_name(computer) {
            return Err(Error::BadComputer);
        }
        let key = new_key();
        let actor = Actor {
            user: login.username.clone(),
            computer: computer.to_owned(),
        };
        self.db.write(|tx| {
            // The user may have been disabled, or given another password, while this one was
            // being checked.
            let now = tx.login_by_id(login.id)?;
            if now.is_none_or(|now| !now.enabled || now.password_hash != login.password_hash) {
                return Err(Error::SignInRefused);
            }
            tx.insert_sign_in_key(&Vault::key_hash(&key), &actor, login.id, can_write)?;
            tx.signed_in_now(login.id)
        })?;
        Ok(SignedIn { key, actor })
    }

    /// Lets a user change their own password, which ends their sign-ins elsewhere. `key` is the
    /// one they are using, which keeps working. A wrong old password is `SignInRefused`.
    pub fn change_own_password(&self, user: i64, key: &str, old: &str, new: &str) -> Result<()> {
        let login = self.db.read(|tx| tx.login_by_id(user))?;
        let Some(login) = login.filter(|login| login.enabled) else {
            return Err(Error::SignInRefused);
        };
        if old.len() > MAX_PASSWORD_BYTES || !verify(old, &login.password_hash) {
            return Err(Error::SignInRefused);
        }
        let new = hash_new(new)?;
        let keep = Vault::key_hash(key).to_string();
        self.db.write(|tx| {
            let now = tx.login_by_id(user)?;
            if now.is_none_or(|now| now.password_hash != login.password_hash) {
                return Err(Error::Changed);
            }
            tx.set_password_hash(user, &new)?;
            tx.touch_user(user)?;
            tx.revoke_sign_ins(user, None, Some(&keep))?;
            let actor = Actor {
                user: login.username.clone(),
                computer: String::new(),
            };
            tx.insert_admin_log(&actor, "changed their own password")
        })
    }

    /// Revokes a key that signing in made. Returns false, and leaves it, for any other.
    pub fn sign_out(&self, key: &str) -> Result<bool> {
        self.db
            .write(|tx| tx.revoke_signed_in_key(&Vault::key_hash(key)))
    }
}

/// Two version 4 UUIDs hold 244 random bits from the operating system.
pub(crate) fn new_key() -> String {
    format!(
        "pdm_{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    )
}

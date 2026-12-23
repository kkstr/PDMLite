//! The owner's username and password. Signing in with them makes a key for one computer, and
//! that key is what the computer keeps. The password itself is never stored.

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

/// For usernames and computer names, which are shown in the history.
fn plain_name(name: &str) -> bool {
    !name.is_empty()
        && name.trim() == name
        && name.chars().count() <= MAX_NAME
        && !name.chars().any(char::is_control)
}

fn hash(password: &str) -> Result<String> {
    let hashed = Argon2::default().hash_password(password.as_bytes());
    Ok(hashed.map_err(|_| Error::Hashing)?.to_string())
}

impl Vault {
    /// Sets the one owner's username and password, replacing any there were. Whoever signed in
    /// with the old ones has to sign in again. Keys from `add_key` keep working.
    pub fn set_password(&self, username: &str, password: &str) -> Result<()> {
        if !plain_name(username) {
            return Err(Error::BadUsername);
        }
        if password.chars().count() < MIN_PASSWORD || password.len() > MAX_PASSWORD_BYTES {
            return Err(Error::BadPassword);
        }
        let hash = hash(password)?;
        self.db.write(|tx| {
            tx.set_owner(username, &hash)?;
            tx.revoke_signed_in()
        })
    }

    /// Makes a key for a computer. A wrong username, a wrong password and a vault without an
    /// owner are refused alike, and after the same work.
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
        let Some((owner, stored)) = self.db.read(|tx| tx.owner())? else {
            hash(password)?;
            return Err(Error::SignInRefused);
        };
        let right = Argon2::default()
            .verify_password(password.as_bytes(), stored.as_str())
            .is_ok();
        if !right || owner.to_lowercase() != username.to_lowercase() {
            return Err(Error::SignInRefused);
        }
        if !plain_name(computer) {
            return Err(Error::BadComputer);
        }
        let key = new_key();
        let actor = Actor {
            user: owner,
            computer: computer.to_owned(),
        };
        self.db.write(|tx| {
            // The password may have been changed while this one was being checked.
            if tx.owner()?.is_none_or(|(_, now)| now != stored) {
                return Err(Error::SignInRefused);
            }
            tx.insert_sign_in_key(&Vault::key_hash(&key), &actor, can_write)
        })?;
        Ok(SignedIn { key, actor })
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

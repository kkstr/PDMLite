//! Users, groups and what they may do. Every change is noted in the admin log, and none may leave
//! the vault without an administrator who can sign in.

use serde::{Deserialize, Serialize};

use crate::account::{hash_new, plain_name};
use crate::db::Tx;
use crate::error::{Error, Result};
use crate::{Actor, KeyInfo, Right, Rights, Vault};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct User {
    /// Never reused.
    pub id: i64,
    pub username: String,
    pub full_name: String,
    /// What is filled in in advance when this user checks or approves.
    #[serde(default)]
    pub initials: String,
    pub enabled: bool,
    pub groups: Vec<i64>,
    pub last_sign_in: Option<String>,
    /// Goes up with every change.
    pub changed: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Group {
    pub id: i64,
    pub name: String,
    pub rights: Vec<Right>,
    pub built_in: bool,
    pub members: Vec<i64>,
    pub changed: i64,
}

/// A user to make.
#[derive(Clone, Deserialize)]
pub struct NewUser {
    pub username: String,
    #[serde(default)]
    pub full_name: String,
    pub password: String,
    #[serde(default)]
    pub groups: Vec<i64>,
    #[serde(default)]
    pub initials: String,
}

/// What a user is changed to.
#[derive(Debug, Clone, Deserialize)]
pub struct UserInput {
    pub username: String,
    pub full_name: String,
    /// Left out, they stay.
    #[serde(default)]
    pub initials: Option<String>,
    pub enabled: bool,
    pub groups: Vec<i64>,
    /// The number it was read with.
    pub changed: i64,
}

/// A group to make, or what one is changed to.
#[derive(Debug, Clone, Deserialize)]
pub struct GroupInput {
    pub name: String,
    pub rights: Vec<Right>,
    /// Left as they are if not given.
    pub members: Option<Vec<i64>>,
    /// The number it was read with. Not used when making one.
    pub changed: Option<i64>,
}

/// A computer a user is signed in on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignIn {
    pub computer: String,
    pub signed_in_at: String,
    pub last_used: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdminEntry {
    /// Higher is newer.
    pub id: i64,
    pub at: String,
    pub user: String,
    pub computer: String,
    pub what: String,
}

/// Who a key belongs to and what it may do.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Me {
    pub user: String,
    pub computer: String,
    pub admin: bool,
    pub full_name: String,
    #[serde(default)]
    pub initials: String,
    pub rights: Rights,
    /// The version of the API, so that a newer program can tell an older server apart.
    pub api: u32,
}

const API: u32 = 2;

/// What a key made by hand may do, as it always could. Never administration.
const HAND_MADE: [Right; 5] = [
    Right::View,
    Right::Edit,
    Right::Rename,
    Right::Delete,
    Right::Folders,
];

/// What a key may do. A key that only reads never does more than view.
pub(crate) fn rights(tx: &Tx, key: &KeyInfo) -> Result<Rights> {
    let mut rights = match key.user_id {
        Some(user) => tx.user_rights(user)?,
        None => HAND_MADE.into(),
    };
    if !key.can_write {
        rights.retain(|&right| right == Right::View);
    }
    Ok(rights)
}

impl Vault {
    /// What a key may do now.
    pub fn rights(&self, key: &KeyInfo) -> Result<Rights> {
        self.db.read(|tx| rights(tx, key))
    }

    pub fn me(&self, key: &KeyInfo) -> Result<Me> {
        self.db.read(|tx| {
            let rights = rights(tx, key)?;
            let user = match key.user_id {
                Some(id) => tx.user(id)?,
                None => None,
            };
            let (full_name, initials) = user
                .map(|user| (user.full_name, user.initials))
                .unwrap_or_default();
            Ok(Me {
                user: key.actor.user.clone(),
                computer: key.actor.computer.clone(),
                admin: rights.contains(&Right::Admin),
                full_name,
                initials,
                rights,
                api: API,
            })
        })
    }

    /// A user's own initials.
    pub fn set_own_initials(&self, key: &KeyInfo, given: &str) -> Result<()> {
        let given = own_initials(given)?;
        self.db.write(|tx| {
            let Some(user) = key.user_id else {
                return Err(Error::Conflict("this key belongs to no user".into()));
            };
            tx.set_initials(user, &given)?;
            tx.touch_user(user)?;
            tx.insert_admin_log(&key.actor, "changed their own initials")
        })
    }

    pub fn accounts(&self) -> Result<Vec<User>> {
        self.db.read(|tx| tx.users())
    }

    pub fn groups(&self) -> Result<Vec<Group>> {
        self.db.read(|tx| tx.groups())
    }

    pub fn add_user(&self, actor: &Actor, user: &NewUser) -> Result<User> {
        check_username(&user.username)?;
        check_full_name(&user.full_name)?;
        let hash = hash_new(&user.password)?;
        let given = own_initials(&user.initials)?;
        self.db.write(|tx| {
            require_new_username(tx, &user.username, None)?;
            let id = tx.insert_user(&user.username, &user.full_name, &hash)?;
            tx.set_initials(id, &given)?;
            set_groups(tx, id, &user.groups)?;
            let made = require_user(tx, id)?;
            tx.insert_admin_log(
                actor,
                &format!("added user {}{}", made.username, in_groups(tx, &made)?),
            )?;
            Ok(made)
        })
    }

    pub fn change_user(&self, actor: &Actor, id: i64, change: &UserInput) -> Result<User> {
        check_full_name(&change.full_name)?;
        self.db.write(|tx| {
            let old = require_user(tx, id)?;
            if old.changed != change.changed {
                return Err(Error::Changed);
            }
            if change.username != old.username {
                check_username(&change.username)?;
                require_new_username(tx, &change.username, Some(id))?;
                tx.rename_check_outs(&old.username, &change.username)?;
                if change.username.to_lowercase() != old.username.to_lowercase() {
                    tx.keep_former_username(id, &old.username)?;
                }
            }
            tx.update_user(id, &change.username, &change.full_name, change.enabled)?;
            if let Some(given) = &change.initials {
                tx.set_initials(id, &own_initials(given)?)?;
            }
            set_groups(tx, id, &change.groups)?;
            tx.touch_user(id)?;
            if !change.enabled {
                tx.revoke_sign_ins(id, None, None)?;
            }
            require_administrator(tx)?;
            let new = require_user(tx, id)?;
            let mut what = Vec::new();
            if new.username != old.username {
                what.push(format!("renamed to {}", new.username));
            }
            if new.initials != old.initials {
                what.push(format!("initials \"{}\"", new.initials));
            }
            if new.full_name != old.full_name {
                what.push(format!("full name \"{}\"", new.full_name));
            }
            if new.enabled != old.enabled {
                what.push(if new.enabled { "enabled" } else { "disabled" }.to_owned());
            }
            if new.groups != old.groups {
                what.push(format!("now{}", in_groups(tx, &new)?));
            }
            let what = if what.is_empty() {
                "nothing".to_owned()
            } else {
                what.join(", ")
            };
            tx.insert_admin_log(actor, &format!("changed user {}: {what}", old.username))?;
            Ok(new)
        })
    }

    /// An administrator gives a user a new password, which ends their sign-ins.
    pub fn reset_password(&self, actor: &Actor, id: i64, password: &str) -> Result<()> {
        let hash = hash_new(password)?;
        self.db.write(|tx| {
            let user = require_user(tx, id)?;
            tx.set_password_hash(id, &hash)?;
            tx.touch_user(id)?;
            tx.revoke_sign_ins(id, None, None)?;
            tx.insert_admin_log(actor, &format!("set the password of {}", user.username))
        })
    }

    /// For the server's own command line: sets the password of a user and ends their sign-ins.
    /// A name that no user has makes a new administrator. Keys from `add_key` keep working.
    pub fn set_password(&self, username: &str, password: &str) -> Result<()> {
        self.set_password_by(&command_line(), username, password)
    }

    pub fn set_password_by(&self, actor: &Actor, username: &str, password: &str) -> Result<()> {
        check_username(username)?;
        let hash = hash_new(password)?;
        self.db.write(|tx| match tx.login(username)? {
            Some(login) => {
                tx.set_password_hash(login.id, &hash)?;
                tx.touch_user(login.id)?;
                tx.revoke_sign_ins(login.id, None, None)?;
                tx.insert_admin_log(actor, &format!("set the password of {}", login.username))
            }
            None => {
                require_new_username(tx, username, None)?;
                let id = tx.insert_user(username, "", &hash)?;
                set_groups(tx, id, &[tx.administrators_group()?])?;
                tx.insert_admin_log(actor, &format!("added administrator {username}"))
            }
        })
    }

    /// For the server's own command line, when nobody can get in: enables a user and makes them
    /// an administrator.
    pub fn restore_administrator(&self, actor: &Actor, username: &str) -> Result<()> {
        self.db.write(|tx| {
            let login = tx
                .login(username)?
                .ok_or_else(|| Error::NotFound(format!("there is no user called {username}")))?;
            tx.update_user(
                login.id,
                &login.username,
                &require_user(tx, login.id)?.full_name,
                true,
            )?;
            let group = tx.administrators_group()?;
            tx.set_membership(login.id, group, true)?;
            tx.touch_user(login.id)?;
            tx.touch_group(group)?;
            let what = format!("enabled {} as an administrator", login.username);
            tx.insert_admin_log(actor, &what)
        })
    }

    pub fn sign_ins(&self, user: i64) -> Result<Vec<SignIn>> {
        self.db.read(|tx| {
            require_user(tx, user)?;
            let found = tx.sign_ins(user)?.into_iter();
            Ok(found
                .map(|(computer, signed_in_at, last_used)| SignIn {
                    computer,
                    signed_in_at,
                    last_used,
                })
                .collect())
        })
    }

    pub fn sign_out_user(&self, actor: &Actor, user: i64, computer: &str) -> Result<()> {
        self.db.write(|tx| {
            let name = require_user(tx, user)?.username;
            if tx.revoke_sign_ins(user, Some(computer), None)? == 0 {
                let message = format!("{name} is not signed in on {computer}");
                return Err(Error::NotFound(message));
            }
            tx.insert_admin_log(actor, &format!("signed {name} out on {computer}"))
        })
    }

    pub fn add_group(&self, actor: &Actor, group: &GroupInput) -> Result<Group> {
        check_name_of("group", &group.name)?;
        self.db.write(|tx| {
            require_new_group_name(tx, &group.name, None)?;
            let id = tx.insert_group(&group.name)?;
            tx.set_group_rights(id, &group.rights.iter().copied().collect())?;
            set_members(tx, id, &[], group.members.as_deref().unwrap_or_default())?;
            let made = require_group(tx, id)?;
            let mut what = format!("added group {}{}", made.name, with_rights(&made));
            what += &who(tx, ", with", &made.members)?;
            tx.insert_admin_log(actor, &what)?;
            Ok(made)
        })
    }

    pub fn change_group(&self, actor: &Actor, id: i64, change: &GroupInput) -> Result<Group> {
        self.db.write(|tx| {
            let old = require_group(tx, id)?;
            if change.changed != Some(old.changed) {
                return Err(Error::Changed);
            }
            let rights: Rights = change.rights.iter().copied().collect();
            if old.built_in && change.name != old.name {
                return Err(Error::Conflict(format!("{} can't be renamed", old.name)));
            }
            if id == tx.administrators_group()? && rights.len() != Right::ALL.len() {
                let message = format!("{} always has every right", old.name);
                return Err(Error::Conflict(message));
            }
            if change.name != old.name {
                check_name_of("group", &change.name)?;
                require_new_group_name(tx, &change.name, Some(id))?;
                tx.rename_group(id, &change.name)?;
            }
            tx.set_group_rights(id, &rights)?;
            if let Some(members) = &change.members {
                set_members(tx, id, &old.members, members)?;
            }
            tx.touch_group(id)?;
            require_administrator(tx)?;
            let new = require_group(tx, id)?;
            let mut what = format!(
                "changed group {}: now {}{}",
                old.name,
                new.name,
                with_rights(&new)
            );
            let missing = |from: &[i64], in_: &[i64]| -> Vec<i64> {
                from.iter()
                    .filter(|id| !in_.contains(id))
                    .copied()
                    .collect()
            };
            what += &who(tx, ", added", &missing(&new.members, &old.members))?;
            what += &who(tx, ", removed", &missing(&old.members, &new.members))?;
            tx.insert_admin_log(actor, &what)?;
            Ok(new)
        })
    }

    pub fn delete_group(&self, actor: &Actor, id: i64) -> Result<()> {
        self.db.write(|tx| {
            let group = require_group(tx, id)?;
            if group.built_in {
                return Err(Error::Conflict(format!("{} can't be deleted", group.name)));
            }
            if !group.members.is_empty() {
                let message = format!("{} still has members", group.name);
                return Err(Error::Conflict(message));
            }
            if tx.group_in_workflow(id)? {
                let message = format!("{} is named by a workflow transition", group.name);
                return Err(Error::Conflict(message));
            }
            tx.delete_group(id)?;
            tx.insert_admin_log(actor, &format!("deleted group {}", group.name))
        })
    }

    /// The newest entries first: at most `limit`, all older than the entry `before`.
    pub fn admin_log(&self, before: Option<i64>, limit: u32) -> Result<Vec<AdminEntry>> {
        self.db.read(|tx| tx.admin_log(before, limit))
    }
}

/// Who the log names for a change made with `pdm` without saying who.
fn command_line() -> Actor {
    Actor {
        user: "pdm on the server".into(),
        computer: String::new(),
    }
}

fn check_username(name: &str) -> Result<()> {
    if plain_name(name) {
        Ok(())
    } else {
        Err(Error::BadUsername)
    }
}

pub(crate) fn check_name_of(kind: &str, name: &str) -> Result<()> {
    if plain_name(name) {
        Ok(())
    } else {
        Err(Error::Invalid(format!(
            "a {kind} name needs 1 to 64 characters, and no space at either end"
        )))
    }
}

/// One to five letters, kept in capitals.
pub(crate) fn initials(what: &str, text: &str) -> Result<String> {
    let letters = text.chars().count();
    if !(1..=5).contains(&letters) || !text.chars().all(char::is_alphabetic) {
        return Err(Error::Invalid(format!("{what} needs 1 to 5 letters")));
    }
    Ok(text.to_uppercase())
}

/// A user may also have none.
fn own_initials(text: &str) -> Result<String> {
    match text.trim() {
        "" => Ok(String::new()),
        text => initials("initials", text),
    }
}

fn check_full_name(name: &str) -> Result<()> {
    if name.chars().count() > 200 || name.chars().any(char::is_control) {
        return Err(Error::Invalid("that full name can't be used".into()));
    }
    Ok(())
}

/// Refuses a name that someone else has, or ever had.
fn require_new_username(tx: &Tx, name: &str, own: Option<i64>) -> Result<()> {
    if let Some((user, now)) = tx.former_username(name)?
        && Some(user) != own
    {
        return Err(Error::Conflict(format!(
            "{name} was the name of {now}, and is never given to anyone else"
        )));
    }
    match tx.login(name)? {
        Some(other) if Some(other.id) != own => Err(Error::Conflict(format!(
            "there is already a user called {}",
            other.username
        ))),
        _ => Ok(()),
    }
}

fn require_new_group_name(tx: &Tx, name: &str, own: Option<i64>) -> Result<()> {
    match tx.group_id(name)? {
        Some(other) if Some(other) != own => Err(Error::Conflict(format!(
            "there is already a group called {name}"
        ))),
        _ => Ok(()),
    }
}

fn require_user(tx: &Tx, id: i64) -> Result<User> {
    tx.user(id)?
        .ok_or_else(|| Error::NotFound(format!("there is no user number {id}")))
}

fn require_group(tx: &Tx, id: i64) -> Result<Group> {
    tx.groups()?
        .into_iter()
        .find(|group| group.id == id)
        .ok_or_else(|| Error::NotFound(format!("there is no group number {id}")))
}

/// Checked inside the change itself, so that two changes at once can't get round it.
fn require_administrator(tx: &Tx) -> Result<()> {
    if tx.administrators()? == 0 {
        return Err(Error::LastAdministrator);
    }
    Ok(())
}

/// Puts a user in exactly these groups. Groups that gain or lose them count as changed.
fn set_groups(tx: &Tx, user: i64, groups: &[i64]) -> Result<()> {
    for group in tx.groups()? {
        let was = group.members.contains(&user);
        let is = groups.contains(&group.id);
        if was != is {
            tx.set_membership(user, group.id, is)?;
            tx.touch_group(group.id)?;
        }
    }
    let known: Vec<i64> = tx.groups()?.iter().map(|group| group.id).collect();
    match groups.iter().find(|id| !known.contains(id)) {
        Some(id) => Err(Error::Invalid(format!("there is no group number {id}"))),
        None => Ok(()),
    }
}

/// Gives a group exactly these members. Users who join or leave count as changed.
fn set_members(tx: &Tx, group: i64, old: &[i64], new: &[i64]) -> Result<()> {
    for &user in old.iter().filter(|user| !new.contains(user)) {
        tx.set_membership(user, group, false)?;
        tx.touch_user(user)?;
    }
    for &user in new.iter().filter(|user| !old.contains(user)) {
        if tx.user(user)?.is_none() {
            return Err(Error::Invalid(format!("there is no user number {user}")));
        }
        tx.set_membership(user, group, true)?;
        tx.touch_user(user)?;
    }
    Ok(())
}

fn in_groups(tx: &Tx, user: &User) -> Result<String> {
    let names: Vec<String> = tx
        .groups()?
        .into_iter()
        .filter(|group| user.groups.contains(&group.id))
        .map(|group| group.name)
        .collect();
    Ok(if names.is_empty() {
        " in no groups".to_owned()
    } else {
        format!(" in {}", names.join(", "))
    })
}

/// The names of these users after a word about them, or nothing if there are none.
fn who(tx: &Tx, word: &str, users: &[i64]) -> Result<String> {
    let mut names = Vec::new();
    for &id in users {
        names.push(require_user(tx, id)?.username);
    }
    Ok(if names.is_empty() {
        String::new()
    } else {
        format!("{word} {}", names.join(", "))
    })
}

fn with_rights(group: &Group) -> String {
    let rights: Vec<String> = group.rights.iter().map(Right::to_string).collect();
    format!(" (rights: {})", rights.join(", "))
}

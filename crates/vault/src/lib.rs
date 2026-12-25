//! The vault core: check-out, check-in, versions, references, backup and restore.
//!
//! Content is stored first and history last, so an interruption never leaves a broken version.
//! See `docs/spec.md` for the behaviour this follows.

mod account;
mod actions;
mod admin;
mod card;
mod checksum;
mod configuration;
mod db;
mod error;
pub mod jobs;
mod name;
mod overwrite;
mod release;
mod rights;
mod store;
mod variables;
mod vault;
mod workflow;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

pub use account::{MIN_PASSWORD, SignedIn};
pub use actions::{
    ActionInput, ActionKind, Export, Job, JobState, LEASE_MINUTES, MAX_ATTEMPTS, TransitionAction,
};
pub use admin::{AdminEntry, Group, GroupInput, Me, NewUser, SignIn, User, UserInput};
pub use card::CARD_FIELDS;
pub use checksum::{Checksum, ParseChecksumError};
pub use configuration::{ConfigurationValues, Configurations, ConfiguredUse};
pub use error::{Error, Result};
/// Whether a file or folder name can be used. Programs that get names from a server check them again.
pub use name::check as check_name;
pub use overwrite::Overwritten;
pub use release::{ContentRelease, ContentUpdate};
pub use rights::{Right, Rights};
pub use variables::{FileKind, Source, Variable, VariableInput, VariableType, WorkedOut};
pub use vault::{Health, Vault};
pub use workflow::{
    Action, Ask, AskInput, Effect, MAX_COMMENT, Prefill, Said, State, StateInput, StateKind,
    StateRef, Transition, TransitionInput, Which, Workflow, WorkflowInput, WorkflowState,
};

/// Who is doing something, and from which computer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Actor {
    pub user: String,
    pub computer: String,
}

/// What goes with the content when adding or checking in.
#[derive(Debug, Clone, Default)]
pub struct CheckIn {
    pub comment: String,
    /// The checksum the content should have. A mismatch refuses the check-in.
    pub expected: Option<Checksum>,
    /// What this version was built from. `None` means "not stated", which is refused if the last
    /// version had references, so they can't be lost by accident.
    pub references: Option<Vec<Reference>>,
    /// Changes to the data card. Fields left out keep their value, and an empty value clears one.
    pub card: BTreeMap<String, String>,
    /// What the configurations hold. If given, it replaces what was there.
    pub configurations: Configurations,
}

/// A file that an assembly or drawing uses.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reference {
    pub name: String,
    /// `None` means the latest version.
    pub version: Option<u32>,
    pub quantity: u32,
    /// Which of its configurations is used. The same file can be listed once for each.
    #[serde(default)]
    pub configuration: Option<String>,
}

/// One side of a recorded reference.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsedVersion {
    pub name: String,
    pub version: u32,
    pub quantity: u32,
}

/// Times here and below are UTC, as `2026-12-22T14:03:11.123Z`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Version {
    pub number: u32,
    pub checksum: Checksum,
    pub size: u64,
    pub comment: String,
    pub at: String,
    pub user: String,
    pub computer: String,
    /// Added from File Explorer, so nobody has read its properties and references. An empty list of
    /// references then says nothing.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unread: bool,
    /// What it held before check-ins that replaced it, newest first. That content is gone, or
    /// soon will be.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub overwritten: Vec<Overwritten>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Checkout {
    pub user: String,
    pub computer: String,
    pub at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "FileAnswer", into = "FileAnswer")]
pub struct FileInfo {
    /// Permanent ID that survives renaming.
    pub uid: String,
    pub name: String,
    pub latest_version: u32,
    pub deleted: bool,
    /// The state, or for one added later the first state that behaves the most like it.
    pub state: State,
    /// The state as it is: what it is stored as, what it is called and what can be done in it.
    pub state_key: String,
    pub state_name: String,
    pub state_kind: StateKind,
    /// The revision the file gets when it is next released. `None` from an older server.
    pub next_revision: Option<u32>,
    /// The latest revision released, if any.
    pub revision: Option<u32>,
    pub part_number: Option<String>,
    /// Where the file is shown when browsing, such as `Projects/Bracket`. Empty is the top level.
    pub folder: String,
    pub checkout: Option<Checkout>,
    /// Names it had before, which no other file can get.
    pub former_names: Vec<String>,
    /// Whether the latest version is one that nobody has read. See `Version::unread`.
    pub unread: bool,
    /// What the latest version holds, which can change while its number stays the same. `None` from
    /// a server where that can't happen.
    pub latest_checksum: Option<Checksum>,
}

/// The state of a file as answers carry it. "state" is always one of the first four, which is all
/// that a program from before states could be added can read. "state_key" is sent beside it when
/// that isn't the whole truth.
#[derive(Serialize, Deserialize)]
struct StateAnswer {
    state: State,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    state_key: Option<String>,
    #[serde(default)]
    state_name: Option<String>,
    #[serde(default)]
    state_kind: Option<StateKind>,
}

impl StateAnswer {
    fn new(state: State, key: String, name: String, kind: StateKind) -> Self {
        Self {
            state,
            state_key: (key != state.id()).then_some(key),
            state_name: Some(name),
            state_kind: Some(kind),
        }
    }

    fn read(self) -> (State, String, String, StateKind) {
        let key = self.state_key.unwrap_or_else(|| self.state.id().to_owned());
        let name = self.state_name.unwrap_or_else(|| self.state.to_string());
        let kind = self.state_kind.unwrap_or(self.state.kind());
        (self.state, key, name, kind)
    }
}

#[derive(Serialize, Deserialize)]
struct FileAnswer {
    uid: String,
    name: String,
    latest_version: u32,
    deleted: bool,
    #[serde(flatten)]
    state: StateAnswer,
    revision: Option<u32>,
    #[serde(default)]
    next_revision: Option<u32>,
    part_number: Option<String>,
    folder: String,
    checkout: Option<Checkout>,
    #[serde(default)]
    former_names: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    unread: bool,
    #[serde(default)]
    latest_checksum: Option<Checksum>,
}

impl From<FileAnswer> for FileInfo {
    fn from(f: FileAnswer) -> Self {
        let (state, state_key, state_name, state_kind) = f.state.read();
        Self {
            uid: f.uid,
            name: f.name,
            latest_version: f.latest_version,
            deleted: f.deleted,
            state,
            state_key,
            state_name,
            state_kind,
            next_revision: f.next_revision,
            revision: f.revision,
            part_number: f.part_number,
            folder: f.folder,
            checkout: f.checkout,
            former_names: f.former_names,
            unread: f.unread,
            latest_checksum: f.latest_checksum,
        }
    }
}

impl From<FileInfo> for FileAnswer {
    fn from(f: FileInfo) -> Self {
        Self {
            uid: f.uid,
            name: f.name,
            latest_version: f.latest_version,
            deleted: f.deleted,
            state: StateAnswer::new(f.state, f.state_key, f.state_name, f.state_kind),
            revision: f.revision,
            next_revision: f.next_revision,
            part_number: f.part_number,
            folder: f.folder,
            checkout: f.checkout,
            former_names: f.former_names,
            unread: f.unread,
            latest_checksum: f.latest_checksum,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogEntry {
    pub seq: i64,
    pub at: String,
    pub user: String,
    pub computer: String,
    pub action: String,
    pub file_uid: String,
    /// The name the file has now.
    pub file_name: String,
    pub version: Option<u32>,
    /// The name before a rename, or the folder before a move.
    #[serde(default)]
    pub was: Option<String>,
    /// For a change of state: the transition and the two states, as they were called then, and
    /// what was said about it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transition: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
    /// What the change set, by variable. An empty value was cleared.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub values: std::collections::BTreeMap<String, String>,
}

/// Renames and moves that happen together, with new content for the files that use what moves.
///
/// Assemblies and drawings store the full paths of what they use, so each one has to be changed in
/// SOLIDWORKS at the same time as the name or folder.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Relocation {
    pub moves: Vec<Move>,
    pub updates: Vec<Update>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Move {
    pub name: String,
    pub new_name: String,
    pub folder: String,
}

/// A file whose content was changed to use the new names and folders.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Update {
    /// The name before the change, if the file itself is renamed too.
    pub name: String,
    /// The version that the content was made from, which must still be the latest.
    pub version: u32,
    pub checksum: Checksum,
    pub size: u64,
}

/// What else is known about an update. All of it can be left out.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct UpdateDetails {
    /// What the configurations of the new content hold. Not stated, those of the file are kept.
    #[serde(flatten)]
    pub configurations: Configurations,
    /// The checksum of the content that the new content was made from. A version can be replaced
    /// and keep its number, so the number alone doesn't tell that it is still the same.
    #[serde(default)]
    pub made_from: Option<Checksum>,
}

/// A computer's way in over the network. The key itself is not kept.
#[derive(Debug, Clone)]
pub struct KeyInfo {
    pub actor: Actor,
    pub can_write: bool,
    pub created_at: String,
    /// Made by signing in with the password, and not with `add_key`.
    pub signed_in: bool,
    /// The user who signed in. Keys made with `add_key` belong to no user.
    pub user_id: Option<i64>,
}

/// A permanent record that a version was released.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Revision {
    pub revision: u32,
    pub version: u32,
    /// The release date.
    pub at: String,
    /// Checked By.
    pub user: String,
    pub computer: String,
}

/// The data card of one version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "CardAnswer", into = "CardAnswer")]
pub struct Card {
    pub name: String,
    pub version: u32,
    /// The state of the file now, not at the time of the version. As in `FileInfo`.
    pub state: State,
    pub state_key: String,
    pub state_name: String,
    pub state_kind: StateKind,
    pub part_number: Option<String>,
    /// How this version was released, if it was.
    pub released: Option<Revision>,
    /// Filled-in fields only. `Vault::variables` lists them all, in order.
    pub fields: BTreeMap<String, String>,
    /// Values that the vault works out, such as the watermark. Shown, never stored or sent back.
    pub worked_out: BTreeMap<String, String>,
    /// Empty if none were recorded.
    pub configurations: ConfigurationValues,
    pub active_configuration: Option<String>,
    /// Whether this version is one that nobody has read. See `Version::unread`.
    pub unread: bool,
}

#[derive(Serialize, Deserialize)]
struct CardAnswer {
    name: String,
    version: u32,
    #[serde(flatten)]
    state: StateAnswer,
    part_number: Option<String>,
    released: Option<Revision>,
    fields: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    worked_out: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    configurations: ConfigurationValues,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    active_configuration: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    unread: bool,
}

impl From<CardAnswer> for Card {
    fn from(c: CardAnswer) -> Self {
        let (state, state_key, state_name, state_kind) = c.state.read();
        Self {
            name: c.name,
            version: c.version,
            state,
            state_key,
            state_name,
            state_kind,
            part_number: c.part_number,
            released: c.released,
            fields: c.fields,
            worked_out: c.worked_out,
            configurations: c.configurations,
            active_configuration: c.active_configuration,
            unread: c.unread,
        }
    }
}

impl From<Card> for CardAnswer {
    fn from(c: Card) -> Self {
        Self {
            name: c.name,
            version: c.version,
            state: StateAnswer::new(c.state, c.state_key, c.state_name, c.state_kind),
            part_number: c.part_number,
            released: c.released,
            fields: c.fields,
            worked_out: c.worked_out,
            configurations: c.configurations,
            active_configuration: c.active_configuration,
            unread: c.unread,
        }
    }
}

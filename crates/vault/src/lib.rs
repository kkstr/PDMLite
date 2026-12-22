//! The vault core: check-out, check-in, versions, references, backup and restore.
//!
//! Content is stored first and history last, so an interruption never leaves a broken version.
//! See `docs/spec.md` for the behaviour this follows.

mod card;
mod checksum;
mod db;
mod error;
pub mod jobs;
mod name;
mod store;
mod vault;
mod workflow;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

pub use card::CARD_FIELDS;
pub use checksum::{Checksum, ParseChecksumError};
pub use error::{Error, Result};
pub use vault::{Health, Vault};
pub use workflow::{Action, State};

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
}

/// A file that an assembly or drawing uses.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reference {
    pub name: String,
    /// `None` means the latest version.
    pub version: Option<u32>,
    pub quantity: u32,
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
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Checkout {
    pub user: String,
    pub computer: String,
    pub at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileInfo {
    /// Permanent ID that survives renaming.
    pub uid: String,
    pub name: String,
    pub latest_version: u32,
    pub deleted: bool,
    pub state: State,
    /// The latest revision released, if any.
    pub revision: Option<u32>,
    pub part_number: Option<String>,
    /// Where the file is shown when browsing, such as `Projects/Bracket`. Empty is the top level.
    pub folder: String,
    pub checkout: Option<Checkout>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogEntry {
    pub seq: i64,
    pub at: String,
    pub user: String,
    pub computer: String,
    pub action: String,
    pub file_uid: String,
    pub file_name: String,
    pub version: Option<u32>,
}

/// A computer's way in over the network. The key itself is not kept.
#[derive(Debug, Clone)]
pub struct KeyInfo {
    pub actor: Actor,
    pub can_write: bool,
    pub created_at: String,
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
pub struct Card {
    pub name: String,
    pub version: u32,
    /// The state of the file now, not at the time of the version.
    pub state: State,
    pub part_number: Option<String>,
    /// How this version was released, if it was.
    pub released: Option<Revision>,
    /// Filled-in fields only. `CARD_FIELDS` lists them all, in order.
    pub fields: BTreeMap<String, String>,
}

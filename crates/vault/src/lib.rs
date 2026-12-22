//! The vault core: check-out, check-in, versions, references, backup and restore.
//!
//! Content is stored first and history last, so an interruption never leaves a broken version.
//! See `docs/spec.md` for the behaviour this follows.

mod checksum;
mod db;
mod error;
mod name;
mod store;
mod vault;

use serde::{Deserialize, Serialize};

pub use checksum::{Checksum, ParseChecksumError};
pub use error::{Error, Result};
pub use vault::{Health, Vault};

/// Who is doing something, and from which computer.
#[derive(Debug, Clone)]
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UsedVersion {
    pub name: String,
    pub version: u32,
    pub quantity: u32,
}

/// Times here and below are UTC, as `2026-12-22T14:03:11.123Z`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Version {
    pub number: u32,
    pub checksum: Checksum,
    pub size: u64,
    pub comment: String,
    pub at: String,
    pub user: String,
    pub computer: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Checkout {
    pub user: String,
    pub computer: String,
    pub at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FileInfo {
    /// Permanent ID that survives renaming.
    pub uid: String,
    pub name: String,
    pub latest_version: u32,
    pub deleted: bool,
    pub checkout: Option<Checkout>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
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

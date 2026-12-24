//! A check-in that replaces the latest version instead of adding another, and what becomes of the
//! content it replaces.

use std::io::Read;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::db::{Bound, Tx};
use crate::vault::{find, find_version, next};
use crate::{Actor, CheckIn, Checksum, Error, Result, Vault, Version};

/// What a version held before it was replaced. Who replaced it is whoever stored what came next.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Overwritten {
    pub checksum: Checksum,
    pub size: u64,
    pub comment: String,
    /// When and by whom it was stored.
    pub at: String,
    pub user: String,
    pub computer: String,
    pub replaced_at: String,
}

impl Version {
    /// Whether it held this content before, and holds other content now.
    pub fn used_to_hold(&self, checksum: &Checksum) -> bool {
        self.checksum != *checksum && self.overwritten.iter().any(|o| o.checksum == *checksum)
    }
}

impl Vault {
    /// Stores new content in place of the latest version, which must be `number`, and lets go of the
    /// file. Refused if anything recorded rests on that version.
    pub fn overwrite(
        &self,
        actor: &Actor,
        name: &str,
        number: u32,
        content: impl Read,
        details: &CheckIn,
    ) -> Result<Version> {
        let allowed = |tx: &Tx| {
            let next = next(tx, actor, name, details)?;
            if next.latest.number != number {
                return Err(Error::Conflict(format!(
                    "version {number} of \"{}\" can't be replaced, because the latest is {}",
                    next.name, next.latest.number
                )));
            }
            match obstacle(tx, next.latest_id)? {
                None => Ok(next),
                Some(reason) => Err(Error::Conflict(format!(
                    "version {number} of \"{}\" can't be replaced, because {reason}. Check it in \
                     as a new version",
                    next.name
                ))),
            }
        };

        // Checked twice for the same reason as in `add`.
        self.db.read(allowed)?;
        let stored = self.store.insert(content, details.expected.as_ref())?;
        self.db.write(|tx| {
            self.store.require(&stored)?;
            let next = allowed(tx)?;
            let id = next.latest_id;
            // Only SOLIDWORKS says what a file uses. A check-in that doesn't has read nothing.
            let unread = details.references.is_none() && tx.is_unread(id)?;
            tx.delete_checkout(next.file)?;
            tx.overwrite_version(id, stored, &details.comment, actor)?;
            tx.insert_configurations(id, &next.configurations)?;
            if unread {
                tx.mark_unread(id)?;
            }
            next.record(tx, actor, "overwrite", id)
        })
    }

    /// The latest version of a file, and why a check-in can't replace it, if it can't. Says nothing
    /// about who has the file checked out.
    pub fn overwritable(&self, name: &str) -> Result<(u32, Option<String>)> {
        self.db.read(|tx| {
            let (file, name) = find(tx, name)?;
            let (id, version) = find_version(tx, file, &name, None)?;
            Ok((version.number, obstacle(tx, id)?))
        })
    }

    /// Removes content that was replaced longer ago than this and that nothing needs any more.
    /// Returns how many files. A backup copies the database first and the content after it, so this
    /// must be longer than a backup takes.
    pub fn clean_overwritten(&self, longer_ago: Duration) -> Result<usize> {
        // Nothing to do is the rule, and then nobody has to wait for it.
        if self
            .db
            .read(|tx| tx.unused_checksums(longer_ago))?
            .is_empty()
        {
            return Ok(0);
        }
        // Nothing can be stored under the same checksum meanwhile: see `Store::require`.
        self.db.write(|tx| {
            let mut removed = 0;
            for checksum in tx.unused_checksums(longer_ago)? {
                removed += usize::from(self.store.remove(&checksum, longer_ago)?);
            }
            Ok(removed)
        })
    }
}

fn obstacle(tx: &Tx, version: i64) -> Result<Option<String>> {
    Ok(tx.bound(version)?.map(|bound| match bound {
        Bound::Released(revision) => format!("it was released as revision {revision}"),
        Bound::Used(name, number) => format!("version {number} of \"{name}\" uses it"),
        Bound::Approved(state) => format!("it has been through a change of state to {state}"),
        Bound::Exported => "other files were made from it".into(),
    }))
}

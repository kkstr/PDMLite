//! The SQL for versions whose content was replaced.

use std::time::Duration;

use rusqlite::params;

use super::Tx;
use crate::{Actor, Checksum, Overwritten, Result, StateKind};

/// What keeps a version from being replaced.
pub(crate) enum Bound {
    Released(u32),
    /// The name and version of a file that uses it.
    Used(String, u32),
    /// The state that it was in, or was moved to.
    Approved(String),
    Exported,
}

impl Tx<'_> {
    /// What a version held before, newest first.
    pub fn overwritten(&self, version: i64) -> Result<Vec<Overwritten>> {
        let mut query = self.0.prepare_cached(
            "SELECT checksum, size, comment, created_at, user, computer, replaced_at
             FROM overwritten WHERE version_id = ?1 ORDER BY id DESC",
        )?;
        let rows = query.query_map([version], |row| {
            Ok(Overwritten {
                checksum: row.get(0)?,
                size: row.get::<_, i64>(1)? as u64,
                comment: row.get(2)?,
                at: row.get(3)?,
                user: row.get(4)?,
                computer: row.get(5)?,
                replaced_at: row.get(6)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Whether something recorded rests on what this version holds.
    pub fn bound(&self, version: i64) -> Result<Option<Bound>> {
        let revision: Option<u32> = self.0.query_row(
            "SELECT max(revision) FROM revisions WHERE version_id = ?1",
            [version],
            |row| row.get(0),
        )?;
        if let Some(revision) = revision {
            return Ok(Some(Bound::Released(revision)));
        }
        if let Some(user) = self.referenced_by(version)?.pop() {
            return Ok(Some(Bound::Used(user.name, user.version)));
        }
        // By name, because that is how a change of state is recorded. A state that has another name
        // now counts as one that approves, which is the safe side.
        let editable: Vec<String> = self
            .workflow()?
            .states
            .into_iter()
            .filter(|state| state.kind == StateKind::Editable)
            .map(|state| state.name)
            .collect();
        let mut query = self.0.prepare(
            "SELECT l.to_state, EXISTS (SELECT 1 FROM log_values WHERE log_seq = l.seq)
             FROM log l WHERE l.version_id = ?1 AND l.to_state IS NOT NULL ORDER BY l.seq",
        )?;
        let mut rows = query.query([version])?;
        while let Some(row) = rows.next()? {
            let state: String = row.get(0)?;
            if row.get(1)? || !editable.contains(&state) {
                return Ok(Some(Bound::Approved(state)));
            }
        }
        let made_from: bool = self.0.query_row(
            "SELECT EXISTS (SELECT 1 FROM jobs WHERE version_id = ?1)
                 OR EXISTS (SELECT 1 FROM written_from WHERE ?1 IN (version_id, from_version_id))",
            [version],
            |row| row.get(0),
        )?;
        Ok(made_from.then_some(Bound::Exported))
    }

    /// Gives a version other content, and notes what it held. Its card, references, configurations
    /// and unread mark are gone afterwards, for the caller to add those of the new content.
    pub fn overwrite_version(
        &self,
        version: i64,
        (checksum, size): (Checksum, u64),
        comment: &str,
        actor: &Actor,
    ) -> Result<()> {
        self.0.execute(
            "INSERT INTO overwritten
                 (version_id, checksum, size, comment, created_at, user, computer, user_id)
             SELECT id, checksum, size, comment, created_at, user, computer, user_id
             FROM versions WHERE id = ?1",
            [version],
        )?;
        for clear in [
            "DELETE FROM card_values WHERE version_id = ?1",
            "DELETE FROM version_references WHERE parent_id = ?1",
            "DELETE FROM configuration_values WHERE version_id = ?1",
            "DELETE FROM version_configurations WHERE version_id = ?1",
            "DELETE FROM unread_versions WHERE version_id = ?1",
        ] {
            self.0.execute(clear, [version])?;
        }
        // Never the same time as before, by which the triggers tell that the new content is in.
        self.0.execute(
            "UPDATE versions SET checksum = ?2, size = ?3, comment = ?4, user = ?5, computer = ?6,
                 user_id = ?7, created_at =
                     CASE strftime('%Y-%m-%dT%H:%M:%fZ', 'now') WHEN created_at
                     THEN strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '+0.001 seconds')
                     ELSE strftime('%Y-%m-%dT%H:%M:%fZ', 'now') END
             WHERE id = ?1",
            params![
                version,
                checksum,
                size as i64,
                comment,
                actor.user,
                actor.computer,
                self.acting()
            ],
        )?;
        Ok(())
    }

    /// Content that was replaced longer ago than this and that nothing in the history needs.
    pub fn unused_checksums(&self, longer_ago: Duration) -> Result<Vec<Checksum>> {
        let mut query = self.0.prepare(
            "SELECT checksum FROM overwritten
             WHERE checksum NOT IN (SELECT checksum FROM versions)
                 AND checksum NOT IN (SELECT checksum FROM exports)
             GROUP BY checksum
             HAVING max(replaced_at) <= strftime('%Y-%m-%dT%H:%M:%fZ', 'now', ?1)",
        )?;
        let rows = query.query_map([format!("-{} seconds", longer_ago.as_secs())], |row| {
            row.get(0)
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

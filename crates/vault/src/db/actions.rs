//! The SQL for jobs and what they made.

use rusqlite::{OptionalExtension, Row, params};

use super::Tx;
use crate::{Actor, Checksum, Error, Export, Job, JobState, LEASE_MINUTES, MAX_ATTEMPTS, Result};

const JOB: &str = "SELECT j.id, f.name, v.number, j.revision, j.action, j.state, j.attempts,
        j.message, j.user, j.at, j.computer, j.lease_until
    FROM jobs j JOIN files f ON f.id = j.file_id JOIN versions v ON v.id = j.version_id";

const EXPORT: &str = "SELECT e.id, e.job_id, f.name, v.number, j.revision, j.action, e.name,
        e.checksum, e.size, e.user, e.at
    FROM exports e JOIN jobs j ON j.id = e.job_id JOIN files f ON f.id = j.file_id
    JOIN versions v ON v.id = j.version_id";

impl Tx<'_> {
    pub fn new_action_id(&self) -> Result<i64> {
        self.0
            .execute("INSERT INTO action_ids DEFAULT VALUES", [])?;
        Ok(self.0.last_insert_rowid())
    }

    /// `action` is the action as JSON.
    pub fn insert_job(
        &self,
        file: i64,
        version: i64,
        revision: Option<u32>,
        action: &str,
        actor: &Actor,
    ) -> Result<()> {
        self.0.execute(
            "INSERT INTO jobs (file_id, version_id, revision, action, user)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![file, version, revision, action, actor.user],
        )?;
        Ok(())
    }

    /// Puts back what a computer took and never answered about.
    pub fn end_old_leases(&self) -> Result<()> {
        self.0.execute(
            "UPDATE jobs SET state = CASE WHEN attempts >= ?1 THEN 'failed' ELSE 'waiting' END,
                 message = 'the computer that took it did not answer in time',
                 taken_by = NULL, computer = NULL, lease_until = NULL
             WHERE state = 'running' AND lease_until <= strftime('%Y-%m-%dT%H:%M:%fZ', 'now')",
            [MAX_ATTEMPTS],
        )?;
        Ok(())
    }

    pub fn jobs(&self, state: Option<JobState>) -> Result<Vec<Job>> {
        let state = state.map(|state| super::name_of(&state));
        let mut query = self.0.prepare(&format!(
            "{JOB} WHERE ?1 IS NULL OR j.state = ?1 ORDER BY j.id"
        ))?;
        let rows = query.query_map([state], job)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn job(&self, id: i64) -> Result<Job> {
        self.0
            .query_row(&format!("{JOB} WHERE j.id = ?1"), [id], job)
            .optional()?
            .ok_or_else(|| Error::NotFound(format!("there is no job number {id}")))
    }

    pub fn job_taker(&self, id: i64) -> Result<Option<String>> {
        Ok(self
            .0
            .query_row("SELECT taken_by FROM jobs WHERE id = ?1", [id], |row| {
                row.get(0)
            })?)
    }

    pub fn take_job(&self, id: i64, actor: &Actor) -> Result<()> {
        self.0.execute(
            "UPDATE jobs SET state = 'running', attempts = attempts + 1, message = '',
                 taken_by = ?2, computer = ?3,
                 lease_until = strftime('%Y-%m-%dT%H:%M:%fZ', 'now', ?4)
             WHERE id = ?1",
            params![
                id,
                actor.user,
                actor.computer,
                format!("+{LEASE_MINUTES} minutes")
            ],
        )?;
        Ok(())
    }

    pub fn renew_job(&self, id: i64) -> Result<()> {
        self.0.execute(
            "UPDATE jobs SET lease_until = strftime('%Y-%m-%dT%H:%M:%fZ', 'now', ?2) WHERE id = ?1",
            params![id, format!("+{LEASE_MINUTES} minutes")],
        )?;
        Ok(())
    }

    /// Undoes a take, and says in the log that it was done.
    pub fn give_back_job(&self, id: i64, actor: &Actor) -> Result<()> {
        self.0.execute(
            "INSERT INTO log (user, computer, action, file_id, version_id, user_id)
             SELECT ?2, ?3, 'give_back_job', file_id, version_id, ?4 FROM jobs WHERE id = ?1",
            params![id, actor.user, actor.computer, self.acting()],
        )?;
        self.0.execute(
            "UPDATE jobs SET state = 'waiting', attempts = attempts - 1, taken_by = NULL,
                 computer = NULL, lease_until = NULL WHERE id = ?1",
            [id],
        )?;
        Ok(())
    }

    pub fn end_job(&self, id: i64, state: JobState, message: &str) -> Result<()> {
        self.0.execute(
            "UPDATE jobs SET state = ?2, message = ?3, taken_by = NULL, computer = NULL,
                 lease_until = NULL WHERE id = ?1",
            params![id, super::name_of(&state), message],
        )?;
        Ok(())
    }

    pub fn redo_job(&self, id: i64) -> Result<()> {
        self.0.execute(
            "UPDATE jobs SET state = 'waiting', attempts = 0, message = '' WHERE id = ?1",
            [id],
        )?;
        Ok(())
    }

    pub fn insert_export(
        &self,
        job: i64,
        name: &str,
        (checksum, size): (Checksum, u64),
        actor: &Actor,
    ) -> Result<i64> {
        self.0.execute(
            "INSERT INTO exports (job_id, name, checksum, size, user, computer)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![job, name, checksum, size as i64, actor.user, actor.computer],
        )?;
        Ok(self.0.last_insert_rowid())
    }

    pub fn exports(&self, file: i64) -> Result<Vec<Export>> {
        let mut query = self
            .0
            .prepare(&format!("{EXPORT} WHERE j.file_id = ?1 ORDER BY e.id DESC"))?;
        let rows = query.query_map([file], export)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn export(&self, id: i64) -> Result<Export> {
        self.0
            .query_row(&format!("{EXPORT} WHERE e.id = ?1"), [id], export)
            .optional()?
            .ok_or_else(|| Error::NotFound(format!("there is no export number {id}")))
    }
}

/// A column that holds JSON, or a word that is one.
fn read<T: serde::de::DeserializeOwned>(
    row: &Row,
    column: usize,
    quoted: bool,
) -> rusqlite::Result<T> {
    let text: String = row.get(column)?;
    let json = if quoted { format!("\"{text}\"") } else { text };
    serde_json::from_str(&json).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(column, rusqlite::types::Type::Text, Box::new(e))
    })
}

fn job(row: &Row) -> rusqlite::Result<Job> {
    Ok(Job {
        id: row.get(0)?,
        file: row.get(1)?,
        version: row.get(2)?,
        revision: row.get(3)?,
        action: read(row, 4, false)?,
        state: read(row, 5, true)?,
        attempts: row.get(6)?,
        message: row.get(7)?,
        by: row.get(8)?,
        at: row.get(9)?,
        computer: row.get(10)?,
        lease_until: row.get(11)?,
    })
}

fn export(row: &Row) -> rusqlite::Result<Export> {
    let action: crate::TransitionAction = read(row, 5, false)?;
    Ok(Export {
        id: row.get(0)?,
        job: row.get(1)?,
        file: row.get(2)?,
        version: row.get(3)?,
        revision: row.get(4)?,
        action_id: action.id,
        action_name: action.name,
        kind: action.kind,
        name: row.get(6)?,
        checksum: row.get(7)?,
        size: row.get::<_, i64>(8)? as u64,
        by: row.get(9)?,
        at: row.get(10)?,
    })
}

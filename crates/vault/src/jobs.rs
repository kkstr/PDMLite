//! What became of the timed jobs, such as the nightly backup. Kept as small files beside the
//! database, so that a failure can still be recorded when the database is what failed.

use std::fs;
use std::io::{self, Write};
use std::path::Path;

use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};

use crate::error::{Error, IoContext, Result};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Job {
    pub name: String,
    pub last_run: Timestamp,
    pub last_success: Option<Timestamp>,
    /// Why the last run failed. `None` if it went well.
    pub error: Option<String>,
}

/// Each job, with how many days may pass between successes. A day or more of slack allows for a
/// computer that was switched off.
const JOBS: [(&str, &str, i64); 3] = [
    ("backup", "backup", 2),
    ("cloud", "cloud copy", 2),
    ("verify", "damage check", 15),
];

pub fn record(vault: &Path, name: &str, now: Timestamp, error: Option<String>) -> Result<()> {
    let last_success = match error {
        None => Some(now),
        Some(_) => read(vault, name)?.and_then(|job| job.last_success),
    };
    let job = Job {
        name: name.to_owned(),
        last_run: now,
        last_success,
        error,
    };
    let folder = vault.join("jobs");
    fs::create_dir_all(&folder).at(&folder)?;
    let path = folder.join(format!("{name}.json"));
    let text = serde_json::to_vec(&job).expect("a job is always valid JSON");
    let mut temp = tempfile::NamedTempFile::new_in(&folder).at(&folder)?;
    temp.write_all(&text).at(&path)?;
    temp.as_file().sync_all().at(&path)?;
    temp.persist(&path).map_err(|e| e.error).at(&path)?;
    Ok(())
}

pub fn read(vault: &Path, name: &str) -> Result<Option<Job>> {
    let path = vault.join("jobs").join(format!("{name}.json"));
    match fs::read(&path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        // An unreadable record must not look like a job that was never set up.
        Ok(text) => Ok(Some(serde_json::from_slice(&text).unwrap_or_else(|_| {
            Job {
                name: name.to_owned(),
                last_run: Timestamp::UNIX_EPOCH,
                last_success: None,
                error: Some("its record can't be read".to_owned()),
            }
        }))),
        Err(source) => Err(Error::Io {
            context: path.display().to_string(),
            source,
        }),
    }
}

/// What the owner needs to know about: jobs that failed or stopped running. Jobs that never ran are
/// not mentioned, because connecting backups is optional. Setting a job up runs it once.
pub fn warnings(vault: &Path, now: Timestamp) -> Result<Vec<String>> {
    let mut warnings = Vec::new();
    for (name, title, days) in JOBS {
        let Some(job) = read(vault, name)? else {
            continue;
        };
        if let Some(error) = job.error {
            warnings.push(format!("The last {title} failed: {error}"));
        }
        let day = |time: Timestamp| time.to_string().chars().take(10).collect::<String>();
        match job.last_success {
            None => warnings.push(format!("No timed {title} has succeeded yet.")),
            Some(last) if now.duration_since(last) > SignedDuration::from_hours(24 * days) => {
                warnings.push(format!("The last good {title} was on {}.", day(last)));
            }
            Some(_) => {}
        }
    }
    Ok(warnings)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn warns_about_failed_and_overdue_jobs_once_they_are_set_up() {
        let dir = tempfile::tempdir().unwrap();
        let time = |text: &str| text.parse::<Timestamp>().unwrap();
        let check = |now| warnings(dir.path(), time(now)).unwrap();
        assert!(check("2026-12-01T00:00:00Z").is_empty());

        for job in ["backup", "verify"] {
            record(dir.path(), job, time("2026-12-01T02:00:00Z"), None).unwrap();
        }
        assert!(check("2026-12-02T20:00:00Z").is_empty());
        let overdue = check("2026-12-04T02:00:00Z");
        assert_eq!(overdue, ["The last good backup was on 2026-12-01."]);
        assert_eq!(check("2026-12-20T02:00:00Z").len(), 2);

        // A failure shows at once, and doesn't hide when the last good one was.
        let failed = Some("disk full".to_owned());
        record(dir.path(), "backup", time("2026-12-02T02:00:00Z"), failed).unwrap();
        assert_eq!(
            check("2026-12-02T03:00:00Z"),
            ["The last backup failed: disk full"]
        );
        let job = read(dir.path(), "backup").unwrap().unwrap();
        assert_eq!(job.last_success, Some(time("2026-12-01T02:00:00Z")));

        fs::write(dir.path().join("jobs/backup.json"), "garbage").unwrap();
        let unreadable = check("2026-12-02T03:00:00Z");
        assert_eq!(
            unreadable[0],
            "The last backup failed: its record can't be read"
        );
    }
}

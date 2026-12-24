//! Regular backups into one folder, keeping the newest few.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use jiff::Timestamp;
use vault::Vault;

/// Shows that a folder is really the backup drive, and not the empty place where it belongs.
const MARKER: &str = "pdmlite-backups.txt";
const PREFIX: &str = "pdmlite-";

pub fn prepare(folder: &Path) -> Result<()> {
    fs::create_dir_all(folder)
        .and_then(|()| {
            fs::write(
                folder.join(MARKER),
                "PDMLite puts backups in this folder, and removes its own old ones.\n\
                 Without this file it takes the backup drive to be missing.\n",
            )
        })
        .with_context(|| format!("preparing {}", folder.display()))
}

/// Makes a new backup, then removes the oldest beyond `keep`. Nothing is removed if it fails, or if
/// something in the vault is damaged: an older backup may have the only whole copy of it.
/// The new one is never removed. Ones dated later than now, as after the clock was set back, are
/// left alone and don't count.
pub fn run(vault: &Vault, folder: &Path, keep: usize, now: Timestamp) -> Result<PathBuf> {
    if !folder.join(MARKER).is_file() {
        bail!(
            "{} is not a prepared backup folder. Is the backup drive connected? For a new folder, \
             run \"pdm backup-prepare\" first",
            folder.display()
        );
    }
    // Colons aren't allowed on Windows drives. An upgrade makes two backups within a second, so the
    // name goes down to milliseconds.
    let name = format!("{PREFIX}{}", now.strftime("%Y-%m-%dT%H%M%S%3fZ"));
    let new = folder.join(name);
    let problems = vault.back_up(&new)?.problems;
    if !problems.is_empty() {
        bail!(
            "{} was made, without what is damaged in the vault: {}. No old backup was removed",
            new.display(),
            problems.join("; ")
        );
    }
    remove_leftovers(folder)?;
    // The names sort by time.
    let older = backups(folder)?.into_iter().filter(|old| *old < new);
    for old in older.collect::<Vec<_>>().iter().rev().skip(keep.max(1) - 1) {
        fs::remove_dir_all(old).with_context(|| format!("removing {}", old.display()))?;
    }
    Ok(new)
}

/// Clears half-made copies that a power cut left behind. They take as much room as a real backup.
fn remove_leftovers(folder: &Path) -> Result<()> {
    for entry in fs::read_dir(folder).with_context(|| format!("reading {}", folder.display()))? {
        let entry = entry?;
        let ours = entry
            .file_name()
            .to_str()
            .is_some_and(|name| name.starts_with(".pdm-unfinished-"));
        // Anything recent might be a copy that is still being made by hand.
        let age = entry.metadata()?.modified()?.elapsed().unwrap_or_default();
        if ours && age > std::time::Duration::from_secs(24 * 60 * 60) {
            fs::remove_dir_all(entry.path())
                .with_context(|| format!("removing {}", entry.path().display()))?;
        }
    }
    Ok(())
}

/// Finished backups made by `run`, oldest first. Anything else in the folder is not ours to touch.
fn backups(folder: &Path) -> Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    for entry in fs::read_dir(folder).with_context(|| format!("reading {}", folder.display()))? {
        let entry = entry?;
        let name = entry.file_name();
        let time = name.to_str().and_then(|name| name.strip_prefix(PREFIX));
        let is_time = time.is_some_and(|time| {
            let shape: String = time
                .chars()
                .map(|c| if c.is_ascii_digit() { '0' } else { c })
                .collect();
            shape == "0000-00-00T000000000Z"
        });
        if is_time && entry.file_type()?.is_dir() && entry.path().join("backup.db").is_file() {
            found.push(entry.path());
        }
    }
    found.sort();
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_newest_and_leaves_everything_else_alone() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::create(&dir.path().join("vault")).unwrap();
        let folder = dir.path().join("drive");
        let run = |day: u32| {
            let now = format!("2026-12-{day:02}T01:00:00Z").parse().unwrap();
            run(&vault, &folder, 2, now)
        };
        // The drive isn't there: refused, and nothing is written in its place.
        assert!(run(1).unwrap_err().to_string().contains("connected"));
        assert!(!folder.exists());

        prepare(&folder).unwrap();
        for other in ["photos", "pdmlite-2020-01-01T000000000Z", "pdmlite-old"] {
            fs::create_dir(folder.join(other)).unwrap();
        }
        for day in 1..=4 {
            run(day).unwrap();
        }
        let mut names: Vec<_> = fs::read_dir(&folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        let expected = [
            "pdmlite-2020-01-01T000000000Z",
            "pdmlite-2026-12-03T010000000Z",
            "pdmlite-2026-12-04T010000000Z",
            MARKER,
            "pdmlite-old",
            "photos",
        ];
        assert_eq!(names, expected);
        // A second one at the same moment is refused rather than replacing the first.
        assert!(run(4).is_err());

        let days = || -> Vec<String> {
            backups(&folder)
                .unwrap()
                .iter()
                .map(|path| path.file_name().unwrap().to_str().unwrap()[16..18].to_owned())
                // Not the folder made above by hand, which holds no backup.
                .collect()
        };
        // The clock is set back. What was just made stays, and so do those from its future.
        let made = run(1).unwrap();
        assert!(made.is_dir(), "the new backup was removed");
        assert_eq!(days(), ["01", "03", "04"]);
        run(2).unwrap();
        assert_eq!(days(), ["01", "02", "03", "04"]);
        // Put right again, and the usual two are kept.
        run(5).unwrap();
        assert_eq!(days(), ["04", "05"]);
    }
}

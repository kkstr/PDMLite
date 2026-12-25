//! Files in the local working folder. The command line and the Windows helper share these rules.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use vault::{Checksum, Vault, Version};

/// Where versions come from: the vault itself, or a server in front of it.
pub trait Source {
    /// Every version of a file, newest first.
    fn history(&self, name: &str) -> Result<Vec<Version>>;
    fn read(&self, name: &str, version: &Version, to: &mut dyn Write) -> Result<()>;
}

impl Source for Vault {
    fn history(&self, name: &str) -> Result<Vec<Version>> {
        Ok(Vault::history(self, name)?)
    }

    fn read(&self, _: &str, version: &Version, to: &mut dyn Write) -> Result<()> {
        Ok(Vault::read(self, version, to)?)
    }
}

pub fn checksum(path: &Path) -> Result<Checksum> {
    let read = || Ok::<_, io::Error>(Checksum::of(File::open(path)?)?.0);
    read()
        .map_err(|e| match e.raw_os_error() {
            Some(code) if cfg!(windows) && NOT_SERVED.contains(&code) => anyhow!(
                "it isn't on this computer yet, and pdm-explorer, which downloads it, isn't running. It starts when you sign in to Windows"
            ),
            _ => e.into(),
        })
        .with_context(|| format!("reading {}", path.display()))
}

/// What Windows says of a file that is only listed while no program serves the folder:
/// ERROR_CLOUD_FILE_PROVIDER_NOT_RUNNING and ERROR_CLOUD_FILE_PROVIDER_TERMINATED.
const NOT_SERVED: [i32; 2] = [362, 404];

/// Where some content stands in the history of a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    /// The newest version that holds it.
    Version(u32),
    /// This version held it, until a check-in replaced that. The vault no longer has it.
    Replaced(u32),
    /// The vault never had it, so it is somebody's work.
    Changed,
}

impl Standing {
    pub fn of(checksum: &Checksum, history: &[Version]) -> Self {
        if let Some(version) = history.iter().find(|v| v.checksum == *checksum) {
            return Self::Version(version.number);
        }
        let was = history.iter().find(|v| v.used_to_hold(checksum));
        was.map_or(Self::Changed, |v| Self::Replaced(v.number))
    }
}

/// Where the content of a local file stands.
pub fn standing(vault: &impl Source, name: &str, path: &Path) -> Result<Standing> {
    // Read after asking, so that the answer is about the file as it is now.
    let history = vault.history(name)?;
    Ok(Standing::of(&checksum(path)?, &history))
}

/// The newest version of `name` with exactly the content of the local file, if there is one.
pub fn matching_version(vault: &impl Source, name: &str, path: &Path) -> Result<Option<Version>> {
    // Read after asking, so that the answer is about the file as it is now.
    let history = vault.history(name)?;
    let local = checksum(path)?;
    Ok(history
        .into_iter()
        .find(|version| version.checksum == local))
}

/// Refuses if putting a file at `path` would lose edits that were never checked in. A copy of what a
/// check-in replaced holds none.
pub fn check_replaceable(vault: &impl Source, name: &str, path: &Path) -> Result<()> {
    if path.try_exists()? {
        // Read after asking, so that the answer is about the file as it is now.
        let history = vault.history(name)?;
        refuse_changed(path, &history)?;
    }
    Ok(())
}

fn refuse_changed(path: &Path, history: &[Version]) -> Result<()> {
    if Standing::of(&checksum(path)?, history) == Standing::Changed {
        bail!(
            "{} has changes that are not in the vault. Move it somewhere else first",
            path.display()
        );
    }
    Ok(())
}

/// What the name of a download starts with until it is whole, so that one left behind by a program that
/// was stopped is known for what it is.
pub const PARTIAL: &str = ".tmpPDMLite-";

/// Puts a version in the folder, replacing what is there only once the new copy is complete.
pub fn place(
    vault: &impl Source,
    name: &str,
    version: &Version,
    folder: &Path,
    writable: bool,
) -> Result<PathBuf> {
    let path = folder.join(name);
    if path.try_exists()? && checksum(&path)? == version.checksum {
        // Already right. Leaving it alone also works while SOLIDWORKS has it open.
        set_writable(&path, writable)?;
        return Ok(path);
    }
    check_replaceable(vault, name, &path)?;
    fs::create_dir_all(folder).with_context(|| format!("creating {}", folder.display()))?;

    let mut temp = tempfile::Builder::new()
        .prefix(PARTIAL)
        .tempfile_in(folder)
        .with_context(|| format!("writing to {}", folder.display()))?;
    vault.read(name, version, &mut temp)?;
    temp.as_file().sync_all()?;
    if checksum(temp.path())? != version.checksum {
        bail!("{name} arrived damaged. Nothing was changed, so try again");
    }
    let mut tries = 0;
    loop {
        // Asked for before the turn is taken, because a slow server would keep others waiting.
        let history = match path.try_exists()? {
            true => Some(vault.history(name)?),
            false => None,
        };
        let turn = Turn::take();
        let mut protected = false;
        if path.try_exists()? {
            let Some(history) = history else {
                continue; // It appeared just now.
            };
            // Again each time, because a large file takes a while, and work may have been saved meanwhile.
            refuse_changed(&path, &history)?;
            // Windows refuses to replace a read-only file.
            protected = fs::metadata(&path)?.permissions().readonly();
            turn.set_writable(&path, true)?;
        }
        match temp.persist(&path) {
            Ok(_) => {
                turn.set_writable(&path, writable)?;
                return Ok(path);
            }
            Err(e) => {
                // The old copy stays, and must not be left open to changes that nobody checked it out for.
                if protected {
                    let _ = turn.set_writable(&path, false);
                }
                // Something may have it open for a moment, such as a virus scanner.
                if e.error.kind() == io::ErrorKind::PermissionDenied && tries < 5 {
                    temp = e.file;
                    tries += 1;
                    drop(turn);
                    std::thread::sleep(Duration::from_millis(40));
                    continue;
                }
                return Err(e.error).with_context(|| {
                    format!(
                        "replacing {}. Is it open in another program?",
                        path.display()
                    )
                });
            }
        }
    }
}

/// Makes a file that was just stored read-only, unless it no longer holds what was stored: `false`
/// means that somebody saved it since, and that it was left as it is.
pub fn protect_stored(path: &Path, stored: &Checksum) -> Result<bool> {
    // Held while it is looked at, so that nothing is written in between. A program that has it open for
    // writing already, such as SOLIDWORKS, is no reason not to look.
    #[cfg(windows)]
    let _held = {
        use std::os::windows::fs::OpenOptionsExt;
        const SHARE_ONLY_READING: u32 = 0x1;
        let mut options = File::options();
        options.read(true).share_mode(SHARE_ONLY_READING).open(path)
    };
    if checksum(path)? != *stored {
        return Ok(false);
    }
    set_writable(path, false)?;
    Ok(true)
}

/// Renames or moves a local copy, which stays read-only.
pub fn rename(from: &Path, to: &Path) -> Result<()> {
    let turn = Turn::take();
    // The File Explorer folder refuses to let go of files that are read-only.
    turn.set_writable(from, true)?;
    let moved = fs::rename(from, to).with_context(|| format!("moving it to {}", to.display()));
    turn.set_writable(if moved.is_ok() { to } else { from }, false)?;
    moved
}

/// The turn to change the protection of local files, which one PDMLite program of this user has at a
/// time. pdm-explorer lifts the protection of a file for a moment to write its status. Without
/// turns, it put it back on a file that pdm-helper had just made writable: a check-out left the file
/// read-only, and replacing it failed with "Access is denied".
///
/// Taking a second turn while holding one waits for nothing, so change the protection through the
/// turn, not with [`set_writable`].
pub struct Turn {
    /// Closing it ends the turn, also when the program is stopped.
    _lock: Option<File>,
}

impl Turn {
    /// Waits for the turn, but not for ever: a program that hangs must not stop all the others.
    pub fn take() -> Self {
        // On Linux nothing works in the folder in the background.
        #[cfg(windows)]
        let lock = Self::wait(Duration::from_secs(5));
        #[cfg(not(windows))]
        let lock = None;
        Self { _lock: lock }
    }

    #[cfg(windows)]
    fn wait(patience: Duration) -> Option<File> {
        let folder = PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("PDMLite");
        fs::create_dir_all(&folder).ok()?;
        let lock = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(folder.join("protection.lock"))
            .ok()?;
        let end = std::time::Instant::now() + patience;
        while lock.try_lock().is_err() {
            if std::time::Instant::now() > end {
                return None;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        Some(lock)
    }

    /// Like SOLIDWORKS PDM, a file is read-only unless it is checked out here.
    pub fn set_writable(&self, path: &Path, writable: bool) -> Result<()> {
        change_protection(path, writable)
    }
}

/// Changes the protection of one file, when it is this program's [`Turn`].
pub fn set_writable(path: &Path, writable: bool) -> Result<()> {
    Turn::take().set_writable(path, writable)
}

fn change_protection(path: &Path, writable: bool) -> Result<()> {
    let change = || {
        let mut permissions = fs::metadata(path)?.permissions();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = permissions.mode();
            permissions.set_mode(if writable {
                mode | 0o200
            } else {
                mode & !0o222
            });
        }
        #[cfg(not(unix))]
        permissions.set_readonly(!writable);
        fs::set_permissions(path, permissions)
    };
    change().with_context(|| format!("changing the read-only setting of {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A vault with one version, where something writes the local file while it is downloading.
    struct WrittenMeanwhile {
        version: Version,
        file: PathBuf,
    }

    impl Source for WrittenMeanwhile {
        fn history(&self, _: &str) -> Result<Vec<Version>> {
            Ok(vec![self.version.clone()])
        }

        fn read(&self, _: &str, _: &Version, to: &mut dyn Write) -> Result<()> {
            fs::write(&self.file, b"my work")?;
            Ok(to.write_all(b"vault")?)
        }
    }

    #[test]
    fn work_saved_during_a_download_is_not_replaced() {
        let (checksum, size) = Checksum::of(&b"vault"[..]).unwrap();
        let version: Version = serde_json::from_value(serde_json::json!({
            "number": 1, "checksum": checksum, "size": size,
            "comment": "", "at": "", "user": "k", "computer": "PC"
        }))
        .unwrap();
        // Without a local copy to begin with, one can still appear.
        let folder = tempfile::tempdir().unwrap();
        let vault = WrittenMeanwhile {
            version: version.clone(),
            file: folder.path().join("P.SLDPRT"),
        };
        let placed = place(&vault, "P.SLDPRT", &version, folder.path(), false);
        assert_eq!(fs::read(&vault.file).unwrap(), b"my work");
        assert!(placed.is_err());
    }

    #[test]
    fn a_copy_of_replaced_content_is_old_and_not_somebodys_work() {
        let sum = |content: &[u8]| Checksum::of(content).unwrap().0;
        let version = |number: u32, content: &[u8], was: &[&[u8]]| -> Version {
            let was = was.iter().map(|was| {
                serde_json::json!({
                    "checksum": sum(was), "size": was.len(), "comment": "", "at": "",
                    "user": "k", "computer": "PC", "replaced_at": ""
                })
            });
            serde_json::from_value(serde_json::json!({
                "number": number, "checksum": sum(content), "size": content.len(),
                "comment": "", "at": "", "user": "k", "computer": "PC",
                "overwritten": was.collect::<Vec<_>>()
            }))
            .unwrap()
        };
        let history = vec![
            version(2, b"vault", &[b"was 2", b"one", b"vault"]),
            version(1, b"one", &[]),
        ];
        let of = |content: &[u8]| Standing::of(&sum(content), &history);
        assert_eq!(of(b"vault"), Standing::Version(2));
        assert_eq!(of(b"was 2"), Standing::Replaced(2));
        // What the vault still has under any number is that version.
        assert_eq!(of(b"one"), Standing::Version(1));
        assert_eq!(of(b"work"), Standing::Changed);

        struct Has(Vec<Version>);
        impl Source for Has {
            fn history(&self, _: &str) -> Result<Vec<Version>> {
                Ok(self.0.clone())
            }
            fn read(&self, _: &str, _: &Version, to: &mut dyn Write) -> Result<()> {
                Ok(to.write_all(b"vault")?)
            }
        }
        let vault = Has(history);
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("P.SLDPRT");
        fs::write(&path, b"was 2").unwrap();
        assert_eq!(matching_version(&vault, "P.SLDPRT", &path).unwrap(), None);
        place(&vault, "P.SLDPRT", &vault.0[0], folder.path(), true).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"vault");
        fs::write(&path, b"work").unwrap();
        place(&vault, "P.SLDPRT", &vault.0[0], folder.path(), true).unwrap_err();
        assert_eq!(fs::read(&path).unwrap(), b"work");
    }

    /// pdm-explorer and pdm-helper can be at the same file at the same moment.
    #[cfg(windows)]
    #[test]
    fn a_file_that_is_busy_for_a_moment_is_still_replaced() {
        use std::os::windows::fs::OpenOptionsExt;

        struct Two(Vec<Version>);
        impl Source for Two {
            fn history(&self, _: &str) -> Result<Vec<Version>> {
                Ok(self.0.clone())
            }
            fn read(&self, _: &str, _: &Version, to: &mut dyn Write) -> Result<()> {
                Ok(to.write_all(b"new")?)
            }
        }
        let version = |number: u32, content: &[u8]| -> Version {
            let (checksum, size) = Checksum::of(content).unwrap();
            serde_json::from_value(serde_json::json!({
                "number": number, "checksum": checksum, "size": size,
                "comment": "", "at": "", "user": "k", "computer": "PC"
            }))
            .unwrap()
        };
        let vault = Two(vec![version(2, b"new"), version(1, b"old")]);
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("P.SLDPRT");
        fs::write(&path, b"old").unwrap();
        // Shared for reading only, so replacing it is refused until this is let go.
        let busy = fs::OpenOptions::new().read(true).share_mode(1).open(&path);
        let busy = busy.unwrap();
        // For good, as when it is open in SOLIDWORKS: it stays as it was, and read-only.
        change_protection(&path, false).unwrap();
        place(&vault, "P.SLDPRT", &vault.0[0], folder.path(), true).unwrap_err();
        assert_eq!(fs::read(&path).unwrap(), b"old");
        assert!(fs::metadata(&path).unwrap().permissions().readonly());
        let other = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(70));
            drop(busy);
        });
        place(&vault, "P.SLDPRT", &vault.0[0], folder.path(), false).unwrap();
        other.join().unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"new");
    }
}

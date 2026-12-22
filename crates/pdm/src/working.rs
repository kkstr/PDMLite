//! Files in the local working folder. In a later build step this moves to the Windows helper.

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use tempfile::NamedTempFile;
use vault::{Checksum, Vault, Version};

pub fn checksum(path: &Path) -> Result<Checksum> {
    let read = || Ok::<_, io::Error>(Checksum::of(File::open(path)?)?.0);
    read().with_context(|| format!("reading {}", path.display()))
}

/// The newest version of `name` with exactly the content of the local file, if there is one.
pub fn matching_version(vault: &Vault, name: &str, path: &Path) -> Result<Option<Version>> {
    let local = checksum(path)?;
    Ok(vault
        .history(name)?
        .into_iter()
        .find(|version| version.checksum == local))
}

/// Refuses if putting a file at `path` would lose edits that were never checked in.
pub fn check_replaceable(vault: &Vault, name: &str, path: &Path) -> Result<()> {
    if path.try_exists()? && matching_version(vault, name, path)?.is_none() {
        bail!(
            "{} has changes that are not in the vault. Move it somewhere else first",
            path.display()
        );
    }
    Ok(())
}

/// Puts a version in the folder, replacing what is there only once the new copy is complete.
pub fn place(
    vault: &Vault,
    name: &str,
    version: &Version,
    folder: &Path,
    writable: bool,
) -> Result<PathBuf> {
    let path = folder.join(name);
    check_replaceable(vault, name, &path)?;
    fs::create_dir_all(folder).with_context(|| format!("creating {}", folder.display()))?;

    let mut temp = NamedTempFile::new_in(folder)
        .with_context(|| format!("writing to {}", folder.display()))?;
    vault.read(version, &mut temp)?;
    temp.as_file().sync_all()?;
    if path.try_exists()? {
        // Windows refuses to replace a read-only file.
        set_writable(&path, true)?;
    }
    temp.persist(&path).map_err(|e| e.error).with_context(|| {
        format!(
            "replacing {}. Is it open in another program?",
            path.display()
        )
    })?;
    set_writable(&path, writable)?;
    Ok(path)
}

/// Like SOLIDWORKS PDM, a file is read-only unless it is checked out here.
pub fn set_writable(path: &Path, writable: bool) -> Result<()> {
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

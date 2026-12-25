//! Which server and folder this computer uses. The add-in's settings window writes them.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow};
use serde::{Deserialize, Deserializer, Serialize};
use vault::Checksum;

use crate::secret;

#[derive(Clone, PartialEq, Eq)]
pub struct Settings {
    pub server: String,
    /// Empty when nobody is signed in.
    pub key: String,
    /// The vault folder on this computer. It has the same folders as the vault.
    pub folder: PathBuf,
    /// The name that holds this computer's check-outs. Kept for when the key no longer works.
    pub computer: Option<String>,
    /// Whether the sign-in stays after Windows is signed out or restarted.
    pub keep: bool,
    /// Whether signing out turns unchanged copies back into files that are only listed.
    pub clear_copies: bool,
    /// Whether a new file in the vault folder is added to the vault by itself.
    pub add_new_files: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            server: String::new(),
            key: String::new(),
            folder: PathBuf::new(),
            computer: None,
            keep: true,
            clear_copies: true,
            add_new_files: true,
        }
    }
}

fn yes() -> bool {
    true
}

/// As written to disk.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Stored {
    server: String,
    /// As earlier versions wrote it, in plain text. Sealed the first time it is read.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    key: String,
    /// The key, encrypted by Windows so that only this Windows user can read it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    sealed: String,
    #[serde(deserialize_with = "tidy")]
    folder: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    computer: Option<String>,
    /// Set for a sign-in that ends with the Windows session, and names that session.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    only_session: String,
    #[serde(default = "yes")]
    clear_copies: bool,
    /// Only written when switched off, so that an earlier version can still read the rest.
    #[serde(default = "yes", skip_serializing_if = "Clone::clone")]
    add_new_files: bool,
}

/// Reads a folder without doubled or trailing slashes. With those, File Explorer can't open the
/// place under This PC and leaves out the right-click menu.
pub fn tidy<'de, D: Deserializer<'de>>(from: D) -> Result<PathBuf, D::Error> {
    PathBuf::deserialize(from).map(|folder| folder.components().collect())
}

impl Settings {
    pub fn path(given: Option<PathBuf>) -> Result<PathBuf> {
        if let Some(path) = given {
            return Ok(path);
        }
        let folder = std::env::var_os("APPDATA").context("there is no application data folder")?;
        Ok(Path::new(&folder).join("PDMLite").join("helper.json"))
    }

    pub fn load(path: &Path) -> Result<Self> {
        let text = fs::read_to_string(path).map_err(|_| {
            anyhow!("this computer isn't connected to a vault yet; open the settings first")
        })?;
        // What the parser says can quote the key, so it is not passed on.
        let stored: Stored =
            serde_json::from_str(&text).map_err(|_| anyhow!("{} can't be read", path.display()))?;
        let keep = stored.only_session.is_empty();
        let over = !keep && secret::session().ok().as_ref() != Some(&stored.only_session);
        let key = if over {
            String::new()
        } else if stored.sealed.is_empty() {
            stored.key.clone()
        } else {
            // One sealed by another user, or on another computer, is as good as none.
            secret::unseal(&stored.sealed).unwrap_or_default()
        };
        let settings = Self {
            server: stored.server,
            key,
            folder: stored.folder,
            computer: stored.computer,
            keep,
            clear_copies: stored.clear_copies,
            add_new_files: stored.add_new_files,
        };
        // A plain key is taken over without asking for the password again. If it can't be written
        // now, it is tried again next time.
        if cfg!(windows) && !stored.key.is_empty() {
            let _ = settings.save(path);
        }
        Ok(settings)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let folder = path.parent().context("the settings file needs a folder")?;
        let partial = path.with_extension("new");
        let (mut plain, mut sealed) = (String::new(), String::new());
        if !self.key.is_empty() {
            if cfg!(windows) {
                sealed = secret::seal(&self.key)?;
            } else {
                plain = self.key.clone();
            }
        }
        let stored = Stored {
            server: self.server.clone(),
            key: plain,
            sealed,
            folder: self.folder.clone(),
            computer: self.computer.clone(),
            only_session: if self.keep {
                String::new()
            } else {
                secret::session()?
            },
            clear_copies: self.clear_copies,
            add_new_files: self.add_new_files,
        };
        fs::create_dir_all(folder)
            .and_then(|()| write_whole(&partial, path, &serde_json::to_vec_pretty(&stored)?))
            .with_context(|| format!("saving {}", path.display()))
    }

    /// Where a file from this folder of the vault belongs on this computer.
    pub fn place_for(&self, vault_folder: &str) -> PathBuf {
        let mut path = self.folder.clone();
        // One at a time, because SOLIDWORKS compares paths as text and expects backslashes.
        path.extend(vault_folder.split('/').filter(|part| !part.is_empty()));
        path
    }

    /// The opposite: the vault folder that a local file belongs in. `None` outside the vault folder.
    pub fn vault_folder(&self, file: &Path) -> Option<String> {
        let mut inside = file.parent()?.components();
        for expected in self.folder.components() {
            let found = inside.next()?.as_os_str().to_string_lossy().to_lowercase();
            if found != expected.as_os_str().to_string_lossy().to_lowercase() {
                return None;
            }
        }
        let parts: Vec<_> = inside
            .map(|part| part.as_os_str().to_string_lossy())
            .collect();
        Some(parts.join("/"))
    }
}

/// Replaces a file whole or not at all, also if the power goes. `partial` lies beside it.
pub(crate) fn write_whole(partial: &Path, path: &Path, content: &[u8]) -> io::Result<()> {
    let mut file = fs::File::create(partial)?;
    file.write_all(content)?;
    file.sync_all()?;
    drop(file);
    fs::rename(partial, path)
}

/// What signing out leaves for the program that serves the folder, which alone can clear copies.
#[derive(Default, Serialize, Deserialize)]
pub struct Clearing {
    /// Names that stay, in lower case.
    pub keep: HashSet<String>,
    /// What the vault said it holds of each file, by the name in the folder in lower case. Nothing else
    /// may be cleared, because a vault that was put back to an earlier copy can lack a version.
    pub stored: HashMap<String, Vec<Checksum>>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_key_is_not_on_disk_in_plain_text() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("helper.json");
        let settings = Settings {
            server: "http://vault".into(),
            key: "not-to-be-seen".into(),
            folder: dir.path().join("files"),
            ..Settings::default()
        };
        // As earlier versions wrote it.
        fs::write(
            &path,
            serde_json::json!({"server": settings.server, "key": settings.key, "folder": settings.folder})
                .to_string(),
        )
        .unwrap();
        assert!(Settings::load(&path).unwrap() == settings);
        if cfg!(windows) {
            assert!(
                !fs::read_to_string(&path)
                    .unwrap()
                    .contains("not-to-be-seen")
            );
        }
        assert!(Settings::load(&path).unwrap() == settings);

        // Not kept: good for this Windows session only.
        let settings = Settings {
            keep: false,
            ..settings
        };
        settings.save(&path).unwrap();
        assert_eq!(Settings::load(&path).unwrap().key, settings.key);
        if cfg!(windows) {
            let text = fs::read_to_string(&path).unwrap();
            let mut stored: serde_json::Value = serde_json::from_str(&text).unwrap();
            stored["only_session"] = "an earlier one".into();
            fs::write(&path, stored.to_string()).unwrap();
            assert_eq!(Settings::load(&path).unwrap().key, "");
        }
    }

    #[test]
    fn folders_match_the_vault() {
        let root = std::env::temp_dir().join("PDM æ");
        let settings = Settings {
            folder: root.clone(),
            ..Settings::default()
        };
        let deep = root.join("Projects").join("Bracket");
        assert_eq!(settings.place_for("Projects/Bracket"), deep);
        assert_eq!(settings.place_for(""), root);
        let screws = root.join("Hardware").join("Bolts & Screws");
        assert_eq!(settings.place_for("Hardware/Bolts & Screws"), screws);
        assert_eq!(
            settings.vault_folder(&screws.join("A")).unwrap(),
            "Hardware/Bolts & Screws"
        );
        let folder = |path: &Path| settings.vault_folder(path);
        assert_eq!(folder(&deep.join("A.SLDPRT")).unwrap(), "Projects/Bracket");
        assert_eq!(folder(&root.join("A.SLDPRT")).unwrap(), "");
        let shouted = std::env::temp_dir().join("PDM Æ").join("x").join("A");
        assert_eq!(folder(&shouted).unwrap(), "x");
        assert_eq!(folder(&std::env::temp_dir().join("PDM æ2").join("A")), None);
        assert_eq!(folder(&std::env::temp_dir().join("A")), None);
    }
}

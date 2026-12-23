//! Which server and folder this computer uses. The add-in's settings window writes them.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow};
use serde::{Deserialize, Deserializer, Serialize};

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub server: String,
    pub key: String,
    /// The vault folder on this computer. It has the same folders as the vault.
    #[serde(deserialize_with = "tidy")]
    pub folder: PathBuf,
    /// The name that holds this computer's check-outs. Kept for when the key no longer works.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub computer: Option<String>,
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
        serde_json::from_str(&text).with_context(|| format!("reading {}", path.display()))
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let folder = path.parent().context("the settings file needs a folder")?;
        let partial = path.with_extension("new");
        fs::create_dir_all(folder)
            .and_then(|()| fs::write(&partial, serde_json::to_vec_pretty(self)?))
            .and_then(|()| fs::rename(&partial, path))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_match_the_vault() {
        let root = std::env::temp_dir().join("PDM æ");
        let settings = Settings {
            server: String::new(),
            key: String::new(),
            folder: root.clone(),
            computer: None,
        };
        let deep = root.join("Projects").join("Bracket");
        assert_eq!(settings.place_for("Projects/Bracket"), deep);
        assert_eq!(settings.place_for(""), root);
        let folder = |path: &Path| settings.vault_folder(path);
        assert_eq!(folder(&deep.join("A.SLDPRT")).unwrap(), "Projects/Bracket");
        assert_eq!(folder(&root.join("A.SLDPRT")).unwrap(), "");
        let shouted = std::env::temp_dir().join("PDM Æ").join("x").join("A");
        assert_eq!(folder(&shouted).unwrap(), "x");
        assert_eq!(folder(&std::env::temp_dir().join("PDM æ2").join("A")), None);
        assert_eq!(folder(&std::env::temp_dir().join("A")), None);
    }
}

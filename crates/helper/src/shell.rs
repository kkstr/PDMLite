//! The vault's entry under This PC.
//!
//! A running program, File Explorer among them, remembers where such an entry led the first time it
//! used it, and no notice to the shell makes it look again. So each vault folder gets an entry of
//! its own: another folder is another entry, which nothing remembers anything about.

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::Result;
use vault::Checksum;
use windows_registry::CURRENT_USER;

pub const ICON: &str = r"%SystemRoot%\system32\imageres.dll,187";

const CLASSES: &str = r"Software\Classes\CLSID";
const THIS_PC: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\MyComputer\NameSpace";
/// Says of a class that PDMLite made it, and for what.
const MARK: &str = "PDMLite.Entry";

/// The entries of one kind. Tests use their own, so that they can't take away the real one.
pub struct Entries {
    /// The start of the class IDs, up to the last group.
    pub prefix: &'static str,
    pub mark: &'static str,
    /// The one ID that earlier versions used for every folder.
    pub earlier: Option<&'static str>,
}

pub const VAULT: Entries = Entries {
    prefix: "{5B0C2F4E-7E0B-4C1C-9D55-",
    mark: "vault",
    earlier: Some("{5B0C2F4E-7E0B-4C1C-9D55-2A6B7D3E9F01}"),
};

impl Entries {
    /// The class ID for a folder. The same folder always has the same one.
    pub fn id(&self, folder: &Path) -> Result<String> {
        let name = folder.to_string_lossy().to_lowercase();
        let (sum, _) = Checksum::of(name.as_bytes())?;
        let sum = sum.to_string();
        Ok(format!("{}{}}}", self.prefix, sum[..12].to_uppercase()))
    }

    /// The IDs this user has of this kind.
    fn present(&self) -> Vec<String> {
        let Ok(all) = CURRENT_USER.open(THIS_PC) else {
            return Vec::new();
        };
        let Ok(keys) = all.keys() else {
            return Vec::new();
        };
        keys.filter(|id| {
            let marked = CURRENT_USER
                .open(format!(r"{CLASSES}\{id}"))
                .and_then(|class| class.get_string(MARK));
            self.earlier.is_some_and(|old| old.eq_ignore_ascii_case(id))
                || marked.is_ok_and(|mark| mark == self.mark)
        })
        .collect()
    }

    fn target(id: &str) -> Option<PathBuf> {
        let bag = format!(r"{CLASSES}\{id}\Instance\InitPropertyBag");
        let bag = CURRENT_USER.open(bag).ok()?;
        Some(bag.get_string("TargetFolderPath").ok()?.into())
    }

    fn take_away(id: &str) {
        // Missing already is just as good.
        let _ = CURRENT_USER.remove_tree(format!(r"{THIS_PC}\{id}"));
        let _ = CURRENT_USER.remove_tree(format!(r"{CLASSES}\{id}"));
    }

    /// Shows the folder under This PC, in the way that Microsoft describes for cloud storage, and
    /// takes away the entries for other folders. Returns the folders those led to.
    pub fn show(&self, folder: &Path) -> Result<Vec<PathBuf>> {
        let id = self.id(folder)?;
        let mut former = Vec::new();
        for old in self.present() {
            let target = Self::target(&old);
            if let Some(target) = target
                && target.to_string_lossy().to_lowercase()
                    != folder.to_string_lossy().to_lowercase()
            {
                former.push(target);
            }
            if !old.eq_ignore_ascii_case(&id) {
                Self::take_away(&old);
            }
        }

        let place = CURRENT_USER.create(format!(r"{CLASSES}\{id}"))?;
        place.set_string("", "PDMLite")?;
        place.set_string(MARK, self.mark)?;
        place.set_u32("System.IsPinnedToNameSpaceTree", 1)?;
        place.set_u32("SortOrderIndex", 0x42)?;
        place.create("DefaultIcon")?.set_expand_string("", ICON)?;
        place
            .create("InProcServer32")?
            .set_expand_string("", r"%SystemRoot%\system32\shell32.dll")?;
        let instance = place.create("Instance")?;
        instance.set_string("CLSID", "{0E5AAE11-A475-4c5b-AB00-C66DE400274E}")?;
        let target = instance.create("InitPropertyBag")?;
        target.set_u32("Attributes", 0x11)?;
        target.set_string("TargetFolderPath", folder.to_string_lossy())?;
        let shell = place.create("ShellFolder")?;
        shell.set_u32("FolderValueFlags", 0x28)?;
        shell.set_u32("Attributes", 0xF080_004D)?;
        CURRENT_USER.create(format!(r"{THIS_PC}\{id}"))?;
        Ok(former)
    }

    pub fn remove(&self) {
        for id in self.present() {
            Self::take_away(&id);
        }
    }
}

/// Tells File Explorer that the entries changed, and takes open windows that still show a former
/// vault folder to the same place in the new one. Both need calls that only PowerShell can make from
/// here. Nothing is shown or brought to the front, and failing is no worse than not trying.
pub fn tell(former: Option<&Path>, folder: &Path) {
    const SCRIPT: &str = r#"
        $ErrorActionPreference = 'SilentlyContinue'
        Add-Type -Namespace PdmLite -Name Shell -MemberDefinition '[DllImport("shell32.dll")] public static extern void SHChangeNotify(int e, uint flags, System.IntPtr a, System.IntPtr b);'
        [PdmLite.Shell]::SHChangeNotify(0x08000000, 0, [IntPtr]::Zero, [IntPtr]::Zero)
        $old = $env:PDM_FORMER
        if (-not $old) { return }
        foreach ($window in @((New-Object -ComObject Shell.Application).Windows())) {
            $at = $window.Document.Folder.Self.Path
            if ($at -ne $old -and -not ($at -and $at.StartsWith($old + '\', 'OrdinalIgnoreCase'))) { continue }
            $to = $env:PDM_FOLDER + $at.Substring($old.Length)
            if (-not (Test-Path -LiteralPath $to)) { $to = $env:PDM_FOLDER }
            $window.Navigate2($to)
        }"#;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let mut command = Command::new("powershell");
    command
        .args(["-NoProfile", "-NonInteractive", "-Command", SCRIPT])
        .env("PDM_FOLDER", folder)
        .env_remove("PDM_FORMER")
        .creation_flags(CREATE_NO_WINDOW);
    if let Some(former) = former {
        command.env("PDM_FORMER", former);
    }
    if let Err(e) = command.spawn() {
        eprintln!("telling File Explorer about the folder: {e}");
    }
}

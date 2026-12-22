//! Keeps the vault folder in File Explorer up to date. It runs in the background from sign-in.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(not(windows))]
fn main() {
    eprintln!("error: File Explorer only exists on Windows");
    std::process::exit(1);
}

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    background::main()
}

#[cfg(windows)]
mod background {
    use std::fs::{self, File};
    use std::io::Write;
    use std::path::{Path, PathBuf};
    use std::process::ExitCode;
    use std::time::Duration;

    use anyhow::{Context, Result};
    use clap::Parser;
    use pdm_helper::explorer::{self, Folder};
    use pdm_helper::settings::Settings;
    use windows_registry::CURRENT_USER;

    #[derive(Parser)]
    #[command(name = "pdm-explorer", version, about = "The vault in File Explorer")]
    struct Cli {
        /// Settings file [default: PDMLite\helper.json in the user's application data]
        #[arg(long, env = "PDM_HELPER_SETTINGS")]
        settings: Option<PathBuf>,
        /// Leave the right-click menu and starting at sign-in alone. For tests
        #[arg(long)]
        folder_only: bool,
        /// Take the vault out of File Explorer again. Files with content stay where they are
        #[arg(long)]
        remove: bool,
        /// Milliseconds between looks at the vault
        #[arg(long, default_value_t = 5000)]
        every: u64,
    }

    /// Only the latest run, and only changes, so it stays small.
    struct Log {
        file: File,
        last: String,
    }

    impl Log {
        fn say(&mut self, text: String) {
            if text != self.last {
                let _ = writeln!(self.file, "{} {text}", jiff::Timestamp::now());
                self.last = text;
            }
        }
    }

    pub fn main() -> ExitCode {
        match run(Cli::parse()) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("error: {e:#}");
                ExitCode::FAILURE
            }
        }
    }

    fn run(cli: Cli) -> Result<()> {
        let path = Settings::path(cli.settings)?;
        if cli.remove {
            if !cli.folder_only {
                menu::remove();
            }
            return match Settings::load(&path) {
                Ok(settings) => explorer::disconnect(&settings.folder),
                Err(_) => Ok(()), // Never connected, so there is nothing to take out.
            };
        }

        fs::create_dir_all(path.parent().context("the settings file needs a folder")?)?;
        let lock = File::create(path.with_extension("lock"))?;
        if lock.try_lock().is_err() {
            return Ok(()); // It already runs.
        }
        let mut log = Log {
            file: File::create(path.with_extension("log"))?,
            last: String::new(),
        };
        let mut current: Option<(Settings, Folder)> = None;
        loop {
            match turn(&path, &mut current, cli.folder_only) {
                Ok(problems) if problems.is_empty() => log.say("up to date".into()),
                Ok(problems) => log.say(problems.join("; ")),
                Err(e) => log.say(format!("{e:#}")),
            }
            std::thread::sleep(Duration::from_millis(cli.every));
        }
    }

    fn turn(
        path: &Path,
        current: &mut Option<(Settings, Folder)>,
        folder_only: bool,
    ) -> Result<Vec<String>> {
        let settings = Settings::load(path)?;
        if let Some((old, _)) = current
            && *old != settings
        {
            let old = old.folder.clone();
            *current = None;
            if old != settings.folder {
                explorer::disconnect(&old)?;
            }
        }
        if current.is_none() {
            let folder = Folder::open(settings.clone())?;
            if !folder_only {
                menu::add(&settings.folder)?;
            }
            *current = Some((settings, folder));
        }
        let (_, folder) = current.as_mut().context("no folder")?;
        folder.sync()
    }

    /// The right-click menu, and starting at sign-in. Both are for this user only.
    mod menu {
        use super::*;

        const MENU: &str = r"Software\Classes\*\shell\PDMLite";
        const START: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
        const ITEMS: [(&str, &str); 11] = [
            ("get-latest", "Get latest version"),
            ("check-out", "Check out"),
            ("check-in", "Check in..."),
            ("undo-check-out", "Undo check-out"),
            ("release", "Release"),
            ("new-revision", "New revision"),
            ("minor-edit", "Minor edit"),
            ("finish-minor-edit", "Finish minor edit"),
            ("retire", "Retire"),
            ("reinstate", "Reinstate"),
            ("status", "Status"),
        ];

        pub fn add(folder: &Path) -> Result<()> {
            let me = std::env::current_exe()?;
            CURRENT_USER
                .create(START)?
                .set_string("PDMLite", format!("\"{}\"", me.display()))?;
            let program = me.with_file_name("PdmLite.Menu.exe");
            let _ = CURRENT_USER.remove_tree(MENU);
            let menu = CURRENT_USER.create(MENU)?;
            menu.set_string("MUIVerb", "PDMLite")?;
            menu.set_string("Icon", r"%SystemRoot%\system32\imageres.dll,187")?;
            // An empty value says that the items follow below.
            menu.set_string("SubCommands", "")?;
            let inside = format!("System.ItemPathDisplay:~<\"{}\\\"", folder.display());
            menu.set_string("AppliesTo", inside)?;
            for (i, (action, title)) in ITEMS.iter().enumerate() {
                let item = CURRENT_USER.create(format!(r"{MENU}\shell\{i:02}"))?;
                item.set_string("MUIVerb", title)?;
                let command = format!("\"{}\" {action} \"%1\"", program.display());
                item.create("command")?.set_string("", command)?;
            }
            Ok(())
        }

        pub fn remove() {
            // Missing already is just as good.
            let _ = CURRENT_USER.remove_tree(MENU);
            if let Ok(start) = CURRENT_USER.create(START) {
                let _ = start.remove_value("PDMLite");
            }
        }
    }
}

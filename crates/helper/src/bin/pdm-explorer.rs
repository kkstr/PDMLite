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
    use pdm_helper::dropped::Adder;
    use pdm_helper::explorer::{self, Folder};
    use pdm_helper::settings::Settings;
    use windows_registry::{CURRENT_USER, LOCAL_MACHINE};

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
        /// Milliseconds a new file has to stay as it is before it is added. For tests
        #[arg(long, default_value_t = 10_000)]
        settle: u64,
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
        let mut adder = Adder::new(&path, Duration::from_millis(cli.settle));
        loop {
            match turn(&path, &mut current, &mut adder, cli.folder_only) {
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
        adder: &mut Adder,
        folder_only: bool,
    ) -> Result<Vec<String>> {
        let settings = Settings::load(path)?;
        if let Some((old, _)) = current
            && *old != settings
        {
            let old = old.folder.clone();
            *current = None;
            if !explorer::same_folder(&old, &settings.folder) {
                explorer::retire(&old, &settings.folder)?;
            }
        }
        if current.is_none() {
            let folder = Folder::open(settings.clone())?;
            if !folder_only {
                menu::add(&settings.folder, !settings.key.is_empty())?;
            }
            *current = Some((settings, folder));
        }
        let (settings, folder) = current.as_mut().context("no folder")?;
        folder.pass_on(adder)?;
        if settings.key.is_empty() {
            let mut problems = clear(path, settings)?;
            if settings.add_new_files {
                let why = "you are signed out of the vault";
                problems.extend(folder.add_dropped(adder, Some(why))?);
            } else {
                adder.off();
            }
            return Ok(problems);
        }
        let synced = folder.sync();
        if !settings.add_new_files {
            adder.off();
            return synced;
        }
        let trouble = synced.as_ref().err().map(|e| format!("{e:#}"));
        let added = folder.add_dropped(adder, trouble.as_deref());
        let mut problems = synced?;
        problems.extend(added?);
        Ok(problems)
    }

    /// After signing out: takes the unchanged copies off the disk, as `pdm-helper sign-out` asked.
    /// What is in use stays asked for, and is tried again.
    fn clear(path: &Path, settings: &Settings) -> Result<Vec<String>> {
        let request = path.with_extension("clear");
        let Ok(text) = fs::read(&request) else {
            return Ok(vec!["signed out".into()]);
        };
        // One that can't be read, such as from an earlier version, doesn't say what the vault holds.
        let Ok(asked) = serde_json::from_slice(&text) else {
            fs::remove_file(&request)?;
            return Ok(vec![
                "the copies stay, because it is not known what the vault holds".into(),
            ]);
        };
        let (_, left) = explorer::clear_copies(&settings.folder, &asked)?;
        if left.is_empty() {
            fs::remove_file(&request)?;
        }
        Ok(left)
    }

    /// The right-click menu, the place under This PC, and starting at sign-in. All for this user
    /// only.
    mod menu {
        use super::*;
        use pdm_helper::shell;

        const MENU: &str = r"Software\Classes\*\shell\PDMLite";
        const START: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
        const ITEMS: [(&str, &str); 7] = [
            ("get-latest", "Get latest version"),
            ("check-out", "Check out"),
            ("check-in", "Check in..."),
            ("undo-check-out", "Undo check-out"),
            // One item, because the workflow says what the changes are called and which are possible.
            ("change-state", "Change state..."),
            ("rename", "Rename or move..."),
            ("status", "Status"),
        ];

        /// Signed out, the menu offers signing in and nothing else.
        pub fn add(folder: &Path, signed_in: bool) -> Result<()> {
            let me = std::env::current_exe()?;
            CURRENT_USER
                .create(START)?
                .set_string("PDMLite", format!("\"{}\"", me.display()))?;
            let program = me.with_file_name("PdmLite.Menu.exe");
            let _ = CURRENT_USER.remove_tree(MENU);
            let menu = CURRENT_USER.create(MENU)?;
            menu.set_string("MUIVerb", "PDMLite")?;
            menu.set_string("Icon", shell::ICON)?;
            // An empty value says that the items follow below.
            menu.set_string("SubCommands", "")?;
            let inside = format!("System.ParsingPath:~<\"{}\\\"", folder.display());
            menu.set_string("AppliesTo", inside)?;
            let items: &[(&str, &str)] = if signed_in {
                &ITEMS
            } else {
                &[("sign-in", "Sign in...")]
            };
            for (i, (action, title)) in items.iter().enumerate() {
                let item = CURRENT_USER.create(format!(r"{MENU}\shell\{i:02}"))?;
                item.set_string("MUIVerb", title)?;
                let command = if signed_in {
                    format!("\"{}\" {action} \"%1\"", program.display())
                } else {
                    let window = me.with_file_name("PdmLite.Admin.exe");
                    format!("\"{}\" --{action}", window.display())
                };
                item.create("command")?.set_string("", command)?;
            }
            place(folder)
        }

        /// Shows the folder under This PC, and takes what was shown for another folder away.
        fn place(folder: &Path) -> Result<()> {
            let former = shell::VAULT.show(folder)?;

            // Windows also gives the folder an entry of its own beside This PC. One is enough.
            let name = explorer::registered_name(folder)?;
            let own = LOCAL_MACHINE
                .open(format!(
                    r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\SyncRootManager\{name}"
                ))
                .and_then(|details| details.get_string("NamespaceCLSID"));
            if let Ok(own) = own {
                CURRENT_USER
                    .create(format!(r"Software\Classes\CLSID\{own}"))?
                    .set_u32("System.IsPinnedToNameSpaceTree", 0)?;
            }
            for old in &former {
                // The folder itself is open already, so trouble with a former one is only logged.
                if let Err(e) = explorer::retire(old, folder) {
                    eprintln!("{}: {e:#}", old.display());
                }
            }
            shell::tell(former.first().map(PathBuf::as_path), folder);
            Ok(())
        }

        pub fn remove() {
            // Missing already is just as good.
            let _ = CURRENT_USER.remove_tree(MENU);
            shell::VAULT.remove();
            if let Ok(start) = CURRENT_USER.create(START) {
                let _ = start.remove_value("PDMLite");
            }
        }
    }
}

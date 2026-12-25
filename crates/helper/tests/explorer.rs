//! Runs the real background program against a real server, and uses its folder from another
//! process, as Explorer and SOLIDWORKS do. Windows only.
#![cfg(windows)]

use std::fs;
use std::io::Write;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cloud_filter::placeholder::{OpenOptions, UpdateOptions};
use cloud_filter::root::{SecurityId, SyncRootIdBuilder, SyncRootInfo};
use pdm_helper::explorer::{FORMER_NOTICE, registered_name, registration_lock, retire, tracked};
use pdm_helper::shell::Entries;
use serde_json::{Value, json};
use vault::{Action, Actor, CheckIn, NewUser, Reference, Vault};
use windows_registry::{CURRENT_USER, LOCAL_MACHINE};
use working::Turn;

/// Windows gives files this mark while their content is not on the computer.
const RECALL_ON_DATA_ACCESS: u32 = 0x0040_0000;

/// Something to do when the server gets a certain request, such as "POST /api/v1/folders", before it answers.
/// The program is in the middle of its look at the vault then.
type Meanwhile = Arc<Mutex<Option<(&'static str, Box<dyn FnOnce() + Send>)>>>;

struct Setup {
    dir: PathBuf,
    meanwhile: Meanwhile,
    program: Option<Child>,
    _runtime: tokio::runtime::Runtime,
}

const SYNC_ROOTS: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\SyncRootManager";

/// The folders that Windows knows as PDMLite's, under the folder these tests make theirs in, with
/// the last part of the name Windows files each under.
fn registered_test_folders() -> Vec<(String, PathBuf)> {
    let Ok(all) = LOCAL_MACHINE.open(SYNC_ROOTS) else {
        return Vec::new();
    };
    let mine = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let mut found = Vec::new();
    for name in all.keys().into_iter().flatten() {
        let Some(account) = name
            .strip_prefix("PDMLite!")
            .and_then(|rest| rest.split('!').nth(1))
        else {
            continue;
        };
        let Ok(roots) = all.open(format!(r"{name}\UserSyncRoots")) else {
            continue;
        };
        for (user, _) in roots.values().into_iter().flatten() {
            if let Ok(folder) = roots.get_string(user).map(PathBuf::from)
                && folder.starts_with(mine)
            {
                found.push((account.to_owned(), folder));
            }
        }
    }
    found
}

fn running(process: &str) -> bool {
    let output = Command::new("tasklist")
        .args(["/FI", &format!("PID eq {process}"), "/NH", "/FO", "CSV"])
        .output()
        .unwrap();
    String::from_utf8_lossy(&output.stdout).contains(&format!("\"{process}\""))
}

/// A run that was stopped half way leaves its folder registered with Windows. Only folders made by
/// these tests, by a process that has ended, are touched.
fn clear_earlier_runs() {
    for (account, folder) in registered_test_folders() {
        // .../explorer-NAME-PROCESS/folder
        let Some(run) = folder.parent() else {
            continue;
        };
        let name = run.file_name().unwrap_or_default().to_string_lossy();
        let ours = name.starts_with("explorer-") && folder.ends_with("folder");
        if !ours || name.rsplit('-').next().is_none_or(running) {
            continue;
        }
        if unregister(&account, &folder) {
            remove_folder(run);
        }
    }
}

/// By its registered name, which works when the folder is long gone.
fn unregister(account: &str, folder: &Path) -> bool {
    let _one_at_a_time = registration_lock().unwrap();
    let done = SecurityId::current_user().and_then(|user| {
        SyncRootIdBuilder::new("PDMLite")
            .user_security_id(user)
            .account_name(account)
            .build()
            .unregister()
    });
    if let Err(e) = &done {
        eprintln!("left registered: {}: {e}", folder.display());
    }
    done.is_ok()
}

fn remove_folder(run: &Path) {
    // Read-only files can't be deleted on Windows.
    for entry in fs::read_dir(run.join("folder")).into_iter().flatten() {
        let _ = working::set_writable(&entry.unwrap().path(), true);
    }
    let _ = fs::remove_dir_all(run);
}

impl Setup {
    fn new(name: &str) -> Self {
        static CLEARED: std::sync::Once = std::sync::Once::new();
        CLEARED.call_once(clear_earlier_runs);
        // Windows refuses vault folders inside the Temp folder.
        // With backslashes only, because Explorer can't open a path that has any other separator, and
        // CARGO_TARGET_DIR may.
        let dir: PathBuf = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("explorer-{name}-{}", std::process::id()))
            .components()
            .collect();
        fs::create_dir_all(&dir).unwrap();
        let root = dir.join("vault");
        Vault::create(&root).unwrap();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let listener = runtime
            .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
            .unwrap();
        let server = format!("http://{}", listener.local_addr().unwrap());
        let meanwhile = Meanwhile::default();
        let hook = meanwhile.clone();
        let app = pdm_server::app(root).layer(axum::middleware::from_fn(
            move |request: axum::extract::Request, next: axum::middleware::Next| {
                let asked = format!("{} {}", request.method(), request.uri().path());
                let act = hook.lock().unwrap().take_if(|(at, _)| asked.ends_with(*at));
                async move {
                    if let Some((_, act)) = act {
                        // Not on the server's own threads: renaming a folder asks the program first,
                        // and that asks the server.
                        tokio::task::spawn_blocking(act).await.unwrap();
                    }
                    next.run(request).await
                }
            },
        ));
        runtime.spawn(async move { axum::serve(listener, app).await });
        let mut s = Self {
            dir,
            meanwhile,
            program: None,
            _runtime: runtime,
        };
        let key = s.vault().add_key(&s.actor("PC"), true).unwrap();
        let settings = json!({"server": server, "key": key, "folder": s.dir.join("folder")});
        fs::write(s.dir.join("helper.json"), settings.to_string()).unwrap();
        s.start();
        s
    }

    fn command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_pdm-explorer"));
        command
            .arg("--folder-only")
            .env("PDM_HELPER_SETTINGS", self.dir.join("helper.json"));
        command
    }

    fn start(&mut self) {
        self.program = Some(self.command().args(["--every", "100"]).spawn().unwrap());
    }

    fn stop(&mut self) {
        if let Some(mut program) = self.program.take() {
            let _ = program.kill();
            let _ = program.wait();
        }
    }

    fn meanwhile(&self, request: &'static str, act: impl FnOnce() + Send + 'static) {
        *self.meanwhile.lock().unwrap() = Some((request, Box::new(act)));
    }

    fn vault(&self) -> Vault {
        Vault::open(&self.dir.join("vault")).unwrap()
    }

    fn actor(&self, computer: &str) -> Actor {
        Actor {
            user: "k".into(),
            computer: computer.into(),
        }
    }

    fn path(&self, file: &str) -> PathBuf {
        self.dir.join("folder").join(file)
    }

    fn add(&self, name: &str, folder: &str, content: &[u8]) {
        let vault = self.vault();
        let pc = self.actor("PC");
        vault.add(&pc, name, content, &CheckIn::default()).unwrap();
        vault.move_to(&pc, name, folder).unwrap();
    }

    /// A new version from another computer.
    fn change(&self, name: &str, content: &[u8]) {
        let laptop = self.actor("LAPTOP");
        self.vault().check_out(&laptop, name).unwrap();
        self.vault()
            .check_in(&laptop, name, content, &CheckIn::default())
            .unwrap();
    }

    /// Far longer than it takes, for when the computer is busy with other things.
    #[track_caller]
    fn wait(&self, what: &str, done: impl Fn() -> bool) {
        let end = Instant::now() + Duration::from_secs(60);
        while !done() {
            if Instant::now() > end {
                let log = fs::read_to_string(self.dir.join("helper.log")).unwrap_or_default();
                let program = self.program.as_ref().map(Child::id);
                let alive = program.is_some_and(|id| running(&id.to_string()));
                panic!("{what} didn't happen. Program {program:?} running: {alive}. Log:\n{log}");
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// Several looks at the vault, for checking that something does not happen.
    fn a_while(&self) {
        std::thread::sleep(Duration::from_millis(800));
    }

    fn helper(&self, args: &[&str]) -> String {
        let output = Command::new(env!("CARGO_BIN_EXE_pdm-helper"))
            .env("PDM_HELPER_SETTINGS", self.dir.join("helper.json"))
            .args(args)
            .output()
            .unwrap();
        String::from_utf8(output.stdout).unwrap()
    }
}

impl Drop for Setup {
    fn drop(&mut self) {
        self.stop();
        let _ = self.command().arg("--remove").status();
        // Now and then that fails, with nothing to show for it.
        let folder = self.dir.join("folder");
        for (account, registered) in registered_test_folders() {
            if registered == folder {
                eprintln!("--remove did not unregister {}", folder.display());
                unregister(&account, &folder);
            }
        }
        remove_folder(&self.dir);
    }
}

fn online_only(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|m| m.file_attributes() & RECALL_ON_DATA_ACCESS != 0)
}

fn read_only(path: &Path) -> bool {
    fs::metadata(path).unwrap().permissions().readonly()
}

/// Writes to a file that isn't checked out. In a turn, because the program protects such a file again
/// at its next look, which could be before the content is there.
fn write_anyway(path: &Path, content: &[u8]) {
    let turn = Turn::take();
    turn.set_writable(path, true).unwrap();
    fs::write(path, content).unwrap();
}

/// The Status column, read the way Explorer reads it.
fn status(path: &Path) -> String {
    let script = r#"
        $i = (New-Object -ComObject Shell.Application).Namespace($env:DIR).ParseName($env:NAME)
        $b = [byte[]]$i.ExtendedProperty('System.StorageProviderCustomStates')
        [Text.Encoding]::Unicode.GetString($b) + [Text.Encoding]::Unicode.GetString($b, 1, $b.Length - 1)"#;
    let output = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .env("DIR", path.parent().unwrap())
        .env("NAME", path.file_name().unwrap())
        .output()
        .unwrap();
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn what_an_interrupted_run_left_registered_is_cleared() {
    // A process that has ended stands in for the run that was stopped.
    let mut gone = Command::new("cmd").args(["/c", "exit"]).spawn().unwrap();
    gone.wait().unwrap();
    let run = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("explorer-left-{}", gone.id()));
    let folder = run.join("folder");
    fs::create_dir_all(&folder).unwrap();
    let settings = run.join("helper.json");
    let content = json!({"server": "http://127.0.0.1:1", "key": "-", "folder": folder});
    fs::write(&settings, content.to_string()).unwrap();
    // Registers the folder, and is stopped before it can take that back.
    let mut program = Command::new(env!("CARGO_BIN_EXE_pdm-explorer"))
        .args(["--folder-only", "--every", "100", "--settings"])
        .arg(&settings)
        .spawn()
        .unwrap();
    let end = Instant::now() + Duration::from_secs(15);
    let registered = || registered_test_folders().iter().any(|(_, f)| *f == folder);
    while !registered() {
        assert!(Instant::now() < end, "the folder was never registered");
        std::thread::sleep(Duration::from_millis(50));
    }
    program.kill().unwrap();
    program.wait().unwrap();
    fs::remove_dir_all(&run).unwrap();

    clear_earlier_runs();
    assert!(!registered());
    assert!(!run.exists());
}

/// Earlier versions named the folder after the path as typed, and Windows takes one name a folder.
#[test]
fn a_folder_registered_under_an_earlier_name_is_taken_over() {
    let mut s = Setup::new("earlier");
    s.add("P.SLDPRT", "", b"one");
    s.wait("the listing", || s.path("P.SLDPRT").exists());
    s.stop();
    assert!(s.command().arg("--remove").status().unwrap().success());
    let folder = s.dir.join("folder");
    let earlier = format!("earlier{}", std::process::id());
    let info = SyncRootInfo::default()
        .with_display_name("PDMLite")
        .with_version("1")
        .with_icon("%SystemRoot%\\system32\\imageres.dll,187")
        .with_path(&folder)
        .unwrap();
    let one_at_a_time = registration_lock().unwrap();
    SyncRootIdBuilder::new("PDMLite")
        .user_security_id(SecurityId::current_user().unwrap())
        .account_name(&earlier)
        .build()
        .register(info)
        .unwrap();
    drop(one_at_a_time);
    let names = || {
        let mine = registered_test_folders().into_iter();
        let here = mine.filter(|(_, f)| *f == folder).map(|(name, _)| name);
        here.collect::<Vec<_>>()
    };
    assert_eq!(names(), std::slice::from_ref(&earlier));
    // Saved with a doubled slash, as the earlier version did.
    let file = s.dir.join("helper.json");
    let mut saved: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    let slash = std::path::MAIN_SEPARATOR_STR;
    saved["folder"] = json!(format!("{}{slash}{slash}folder", s.dir.display()));
    fs::write(&file, saved.to_string()).unwrap();
    s.add("Q.SLDPRT", "", b"two");
    s.start();
    s.wait("the listing", || s.path("Q.SLDPRT").exists());
    // Under the name for the tidy path, which is the one everything else goes by.
    let ours = registered_name(&folder).unwrap();
    assert_eq!(names(), [ours.rsplit('!').next().unwrap()]);
    assert_eq!(fs::read(s.path("P.SLDPRT")).unwrap(), b"one");
}

#[test]
fn files_are_listed_first_and_downloaded_when_opened() {
    let s = Setup::new("list");
    let large: Vec<u8> = (0..3_000_001_u32).map(|i| (i % 251) as u8).collect();
    s.add("Bærearm 1.SLDPRT", "Projects/Bolts & Screws", &large);
    s.add("Empty.txt", "", b"");
    let part = s.path(r"Projects\Bolts & Screws\Bærearm 1.SLDPRT");
    s.wait("the listing", || {
        part.exists() && s.path("Empty.txt").exists()
    });
    assert!(online_only(&part) && read_only(&part));
    assert_eq!(fs::metadata(&part).unwrap().len(), large.len() as u64);

    // A newer version replaces what is listed, because nothing was downloaded yet.
    s.change("Bærearm 1.SLDPRT", &large[..2_000_000]);
    s.wait("the new size", || {
        fs::metadata(&part).unwrap().len() == 2_000_000
    });
    assert!(fs::read(&part).unwrap() == large[..2_000_000]);
    assert!(!online_only(&part));
    assert_eq!(fs::read(s.path("Empty.txt")).unwrap(), b"");

    // Once downloaded, it only changes when k asks for that.
    s.change("Bærearm 1.SLDPRT", b"three");
    s.wait("the status", || {
        status(&part).contains("Version 2, and the latest is 3")
    });
    assert_eq!(fs::metadata(&part).unwrap().len(), 2_000_000);
    let answer = s.helper(&["open", "Bærearm 1.SLDPRT"]);
    assert!(answer.contains("\"ok\""), "{answer}");
    assert_eq!(fs::read(&part).unwrap(), b"three");
    s.wait("the status", || !status(&part).contains("latest is"));

    // Explorer's "Free up space" and "Always keep on this device" only set these marks.
    let mark = |marks: [&str; 2]| {
        let done = Command::new("attrib").args(marks).arg(&part).status();
        assert!(done.unwrap().success());
    };
    mark(["+U", "-P"]);
    s.wait("the space to be freed", || online_only(&part));
    mark(["-U", "+P"]);
    s.wait("the download", || !online_only(&part));

    // Moving it in the vault moves it here. The folder it leaves is still the vault's, and stays
    // until it is removed there.
    s.vault()
        .move_to(&s.actor("PC"), "Bærearm 1.SLDPRT", "Done")
        .unwrap();
    let moved = s.path(r"Done\Bærearm 1.SLDPRT");
    s.wait("the move", || moved.exists());
    assert!(s.path("Projects").is_dir());
    for folder in ["Projects/Bolts & Screws", "Projects"] {
        s.vault().remove_folder(folder).unwrap();
    }
    // Folders go after all the files of a look at the vault are done with, and the protection is
    // only off while a file is being moved or its status written. So by now it is back.
    s.wait("the folders to go", || !s.path("Projects").exists());
    assert!(read_only(&moved));
    assert_eq!(fs::read(&moved).unwrap(), b"three");
}

#[test]
fn a_rename_in_the_vault_renames_the_file_here() {
    let s = Setup::new("rename");
    s.add("Old.SLDPRT", "", b"listed only");
    s.add("Have.SLDPRT", "", b"downloaded");
    s.wait("the listing", || {
        s.path("Old.SLDPRT").exists() && s.path("Have.SLDPRT").exists()
    });
    assert_eq!(fs::read(s.path("Have.SLDPRT")).unwrap(), b"downloaded");
    for name in ["Old.SLDPRT", "Have.SLDPRT"] {
        let change = vault::Relocation {
            moves: vec![vault::Move {
                name: name.into(),
                new_name: format!("New {name}"),
                folder: "Jigs".into(),
            }],
            updates: Vec::new(),
        };
        s.vault()
            .relocate(&s.actor("LAPTOP"), &change, &b""[..])
            .unwrap();
    }
    let (listed, had) = (
        s.path(r"Jigs\New Old.SLDPRT"),
        s.path(r"Jigs\New Have.SLDPRT"),
    );
    s.wait("the new names", || listed.exists() && had.exists());
    s.a_while();
    assert!(!s.path("Old.SLDPRT").exists() && !s.path("Have.SLDPRT").exists());
    assert!(online_only(&listed) && !online_only(&had));
    assert_eq!(fs::read(&listed).unwrap(), b"listed only");
    assert!(read_only(&listed) && read_only(&had));
}

#[test]
fn a_listed_file_that_was_moved_still_gets_new_versions() {
    let s = Setup::new("moved");
    s.add("P.SLDPRT", "", b"one");
    s.wait("the listing", || s.path("P.SLDPRT").exists());
    // Renaming it here, as the program now does, makes Windows drop its in-sync mark.
    s.vault()
        .move_to(&s.actor("PC"), "P.SLDPRT", "Jigs")
        .unwrap();
    let moved = s.path(r"Jigs\P.SLDPRT");
    // The protection is off for a moment while the Status column is written.
    s.wait("the move", || moved.exists() && read_only(&moved));
    s.change("P.SLDPRT", b"version two");
    // The size arrives a moment before the file is marked read-only again.
    s.wait("the new size", || {
        fs::metadata(&moved).is_ok_and(|m| m.len() == 11)
            && online_only(&moved)
            && read_only(&moved)
    });
    assert_eq!(fs::read(&moved).unwrap(), b"version two");
}

#[test]
fn a_changed_file_is_not_replaced_after_a_move() {
    let s = Setup::new("changed");
    s.add("P.SLDPRT", "", b"one");
    let p = s.path("P.SLDPRT");
    s.wait("the listing", || p.exists());
    // Emptied without ever being downloaded, which is as little as a change can leave behind.
    write_anyway(&p, b"");
    s.vault()
        .move_to(&s.actor("PC"), "P.SLDPRT", "Jigs")
        .unwrap();
    s.change("P.SLDPRT", b"version two");
    s.a_while();
    assert_eq!(fs::read(&p).unwrap(), b"");
    assert!(!s.path(r"Jigs\P.SLDPRT").exists());
}

#[test]
fn a_file_partly_here_and_not_in_sync_is_left_alone() {
    let mut s = Setup::new("partly");
    let content = vec![7; 100_000];
    s.add("P.SLDPRT", "", &content);
    let p = s.path("P.SLDPRT");
    s.wait("the listing", || p.exists());
    assert!(fs::read(&p).unwrap() == content);
    s.stop();
    // As after a download that was cut short, on a file that was also renamed.
    let mut details = OpenOptions::new().exclusive().open(&p).unwrap();
    details
        .update(
            UpdateOptions::default()
                .dehydrate_ranges(std::iter::once(0..4096))
                .mark_not_in_sync(),
            None,
        )
        .unwrap();
    drop(details);
    assert!(online_only(&p));
    s.change("P.SLDPRT", b"version two");
    s.start();
    s.wait("the report", || {
        let log = fs::read_to_string(s.dir.join("helper.log")).unwrap_or_default();
        log.contains("P.SLDPRT: ") && log.contains("left alone")
    });
    assert!(online_only(&p));
    assert_eq!(fs::metadata(&p).unwrap().len(), content.len() as u64);
}

#[test]
fn a_file_that_appears_during_a_move_is_not_replaced() {
    let mut s = Setup::new("appears");
    s.add("P.SLDPRT", "", b"one");
    let p = s.path("P.SLDPRT");
    s.wait("the listing", || p.exists());
    assert_eq!(fs::read(&p).unwrap(), b"one");
    s.stop();
    s.vault()
        .move_to(&s.actor("PC"), "P.SLDPRT", "Jigs")
        .unwrap();
    let new = s.path(r"Jigs\P.SLDPRT");
    let appears = new.clone();
    s.meanwhile("/P.SLDPRT/versions", move || {
        fs::create_dir_all(appears.parent().unwrap()).unwrap();
        fs::write(appears, b"my work").unwrap();
    });
    fs::remove_file(s.dir.join("helper.log")).unwrap();
    s.start();
    // It writes there once it has finished a look at the vault.
    s.wait("the first look", || {
        fs::read_to_string(s.dir.join("helper.log")).is_ok_and(|log| !log.is_empty())
    });
    assert!(new.exists());
    assert_eq!(fs::read(&new).unwrap(), b"my work");
    assert_eq!(fs::read(&p).unwrap(), b"one");
}

/// Copying keeps the time a file was saved, so a changed file can look untouched.
#[test]
fn a_change_that_keeps_size_and_time_is_not_taken_for_the_old_content() {
    let mut s = Setup::new("same");
    s.add("P.SLDPRT", "", b"one");
    let p = s.path("P.SLDPRT");
    s.wait("the listing", || p.exists());
    // The same content as an ordinary file, as the helper puts it here.
    s.stop();
    working::set_writable(&p, true).unwrap();
    fs::remove_file(&p).unwrap();
    fs::write(&p, b"one").unwrap();
    working::set_writable(&p, false).unwrap();
    let saved = fs::metadata(&p).unwrap().modified().unwrap();
    s.start();
    s.wait("the file to be tracked", || {
        tracked(&p).is_some_and(|(n, _)| n == 1)
    });
    let turn = Turn::take();
    turn.set_writable(&p, true).unwrap();
    let mut file = fs::File::options().write(true).open(&p).unwrap();
    file.write_all(b"two").unwrap();
    file.set_modified(saved).unwrap();
    drop(file);
    turn.set_writable(&p, false).unwrap();
    drop(turn);
    s.a_while();
    // "Free up space" in Explorer.
    let done = Command::new("attrib").args(["+U", "-P"]).arg(&p).status();
    assert!(done.unwrap().success());
    s.a_while();
    assert!(!online_only(&p), "the changed content was thrown away");
    assert_eq!(fs::read(&p).unwrap(), b"two");
}

#[test]
fn work_in_the_folder_is_never_lost() {
    let mut s = Setup::new("work");
    for name in ["P.SLDPRT", "Q.SLDPRT", "R.SLDPRT"] {
        s.add(name, "", b"one");
    }
    let (p, q) = (s.path("P.SLDPRT"), s.path("Q.SLDPRT"));
    s.wait("the listing", || s.path("R.SLDPRT").exists());

    // Vault files are protected, wherever they are stored.
    assert_eq!(fs::read(&p).unwrap(), b"one");
    for path in [&p, &q] {
        assert!(fs::rename(path, s.path("X.SLDPRT")).is_err());
        assert!(fs::write(path, b"no").is_err());
        assert!(
            Command::new("cmd")
                .args(["/c", "del", "/f"])
                .arg(path)
                .status()
                .is_ok()
        );
        s.wait("the file to be there still", || path.exists());
    }

    let answer = s.helper(&["check-out", p.to_str().unwrap()]);
    assert!(answer.contains("\"ok\""), "{answer}");
    s.wait("the status", || status(&p).contains("Checked out here"));
    // SOLIDWORKS saves to a new file, and then swaps the two.
    fs::write(s.path("~temp"), b"my work").unwrap();
    fs::rename(&p, s.path("~old")).unwrap();
    fs::rename(s.path("~temp"), &p).unwrap();
    fs::remove_file(s.path("~old")).unwrap();
    // Not even by asking for the space back.
    assert!(
        Command::new("attrib")
            .arg("+U")
            .arg(&p)
            .status()
            .unwrap()
            .success()
    );
    // Work that was never checked in, on a file that wasn't checked out.
    write_anyway(&q, b"by accident");
    fs::create_dir(s.path("Mine")).unwrap();
    fs::write(s.path(r"Mine\New.SLDPRT"), b"new").unwrap();

    s.vault()
        .move_to(&s.actor("PC"), "Q.SLDPRT", "Elsewhere")
        .unwrap();
    s.change("Q.SLDPRT", b"two");
    s.vault().delete(&s.actor("PC"), "R.SLDPRT").unwrap();
    s.wait("the deleted file to go", || !s.path("R.SLDPRT").exists());
    s.a_while();
    s.stop();
    s.start();
    s.a_while();
    let kept = |file: &str, content: &[u8]| assert_eq!(fs::read(s.path(file)).unwrap(), content);
    kept("P.SLDPRT", b"my work");
    kept("Q.SLDPRT", b"by accident");
    kept(r"Mine\New.SLDPRT", b"new");
}

/// New > Folder, as the shell does it. The folder is k's, so it stays, also while it is empty.
#[test]
fn a_folder_made_in_explorer_stays_also_when_empty() {
    let mut s = Setup::new("folders");
    s.add("P.SLDPRT", "Parts", b"one");
    let inside = s.path("Parts");
    s.wait("the listing", || s.path(r"Parts\P.SLDPRT").exists());
    let script = r#"
        $shell = New-Object -ComObject Shell.Application
        foreach ($at in $env:TOP, $env:INSIDE) {
            $shell.Namespace($at).NewFolder('New folder')
            for ($i = 0; $i -lt 100 -and !(Test-Path "$at\New folder"); $i++) { Start-Sleep -m 50 }
        }
        # The name is typed after the folder is made.
        $shell.Namespace($env:TOP).ParseName('New folder').Name = 'Jigs'"#;
    let done = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .env("TOP", s.path(""))
        .env("INSIDE", &inside)
        .status()
        .unwrap();
    assert!(done.success());
    let made = [s.path("Jigs"), inside.join("New folder")];
    s.wait("the folders", || made.iter().all(|f| f.is_dir()));
    s.a_while();
    s.stop();
    s.start();
    // Once the vault file has moved, the program has looked at every folder again.
    s.vault()
        .move_to(&s.actor("PC"), "P.SLDPRT", "Done")
        .unwrap();
    s.wait("the move", || s.path(r"Done\P.SLDPRT").exists());
    s.a_while();
    assert!(made.iter().all(|f| f.is_dir()));
}

/// What has to come before a file in work can be released.
fn check_and_approve(vault: &Vault, actor: &Actor, name: &str) {
    for (step, key) in [("Checked", "check"), ("Approved", "approve")] {
        let values = [
            (format!("{step} By"), "ab".to_owned()),
            (format!("{step} Date"), "2026-01-02".to_owned()),
        ];
        let said = vault::Said {
            comment: None,
            values: values.into(),
        };
        vault
            .transition(actor, name, vault::Which::Key(key), &said)
            .unwrap();
    }
}

#[test]
fn checking_in_a_new_file_puts_it_in_the_same_folder() {
    let mut s = Setup::new("new");
    s.add("First.txt", "", b"1");
    s.wait("the listing", || s.path("First.txt").exists());
    fs::create_dir_all(s.path(r"Jigs\Drill")).unwrap();
    let new = s.path(r"Jigs\Drill\Note.txt");
    fs::write(&new, b"note").unwrap();
    let request = json!({"file": new, "comment": "", "card": {}, "references": []});
    fs::write(s.dir.join("request.json"), request.to_string()).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_pdm-helper"))
        .env("PDM_HELPER_SETTINGS", s.dir.join("helper.json"))
        .arg("check-in")
        .stdin(fs::File::open(s.dir.join("request.json")).unwrap())
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(s.vault().file("Note.txt").unwrap().folder, "Jigs/Drill");
    check_and_approve(&s.vault(), &s.actor("PC"), "Note.txt");
    s.vault()
        .change_state(&s.actor("PC"), "Note.txt", Action::Release)
        .unwrap();
    s.wait("the status", || {
        status(&new).contains("Released, revision 0")
    });
    assert_eq!(fs::read(&new).unwrap(), b"note");

    // Without the program, files that are here still open. The others say why they don't.
    s.stop();
    assert_eq!(fs::read(&new).unwrap(), b"note");
    assert!(fs::read(s.path("First.txt")).is_err());
    s.start();
    s.wait("the download", || {
        fs::read(s.path("First.txt")).is_ok_and(|c| c == b"1")
    });
}

#[test]
fn a_bad_name_from_the_server_is_left_out_and_the_rest_is_listed() {
    let s = Setup::new("bad-name");
    s.add("Bad.txt", "", b"bad");
    let db = rusqlite::Connection::open(s.dir.join("vault").join("vault.db")).unwrap();
    db.execute(
        "UPDATE files SET folder = '../outside' WHERE name = 'Bad.txt'",
        [],
    )
    .unwrap();
    // Added after the bad one, and after it in the list.
    s.add("Good.txt", "", b"good");
    s.wait("the listing", || s.path("Good.txt").exists());
    s.wait("the report", || {
        fs::read_to_string(s.dir.join("helper.log")).is_ok_and(|log| log.contains("can't be kept"))
    });
    assert!(!s.dir.join("outside").exists());
}

/// The same folder written with a doubled slash and in other capitals.
fn respelled(folder: &Path) -> String {
    let parent = folder.parent().unwrap().to_str().unwrap().to_uppercase();
    let name = folder.file_name().unwrap().to_str().unwrap().to_uppercase();
    let slash = std::path::MAIN_SEPARATOR_STR;
    format!("{parent}{slash}{slash}{name}")
}

#[test]
fn a_vault_folder_spelled_differently_is_left_connected() {
    let s = Setup::new("spelled");
    s.add("P.SLDPRT", "", b"one");
    let p = s.path("P.SLDPRT");
    s.wait("the listing", || p.exists());
    let folder = s.dir.join("folder");
    retire(Path::new(&respelled(&folder)), &folder).unwrap();
    assert!(registered_test_folders().iter().any(|(_, f)| *f == folder));
    assert!(!s.path(FORMER_NOTICE).exists());
    // Still served: it is downloaded when opened.
    assert!(online_only(&p));
    assert_eq!(fs::read(&p).unwrap(), b"one");
}

/// File Explorer remembers where an entry under This PC led, so another folder must get another one.
#[test]
fn another_vault_folder_gets_another_entry_under_this_pc() {
    // Of its own kind, so that the real entry is never touched.
    let entries = Entries {
        prefix: "{7E57C0DE-5C4A-4B1D-9C0E-",
        mark: "test",
        earlier: None,
    };
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("entry-{}", std::process::id()));
    let (a, b) = (dir.join("a"), dir.join("b"));
    let classes = |id: &str| {
        CURRENT_USER.open(format!(
            r"Software\Classes\CLSID\{id}\Instance\InitPropertyBag"
        ))
    };
    let target = |id: &str| {
        classes(id)
            .and_then(|k| k.get_string("TargetFolderPath"))
            .ok()
    };
    let (first, second) = (entries.id(&a).unwrap(), entries.id(&b).unwrap());
    assert_ne!(first, second);
    assert_eq!(first, entries.id(&dir.join("A")).unwrap());

    assert!(entries.show(&a).unwrap().is_empty());
    assert_eq!(target(&first).as_deref(), a.to_str());
    // The folder it led to is reported, and its entry is gone.
    assert_eq!(entries.show(&b).unwrap(), std::slice::from_ref(&a));
    assert_eq!(target(&first), None);
    assert_eq!(target(&second).as_deref(), b.to_str());
    assert!(entries.show(&b).unwrap().is_empty());
    // A target saved with a doubled slash and other capitals, as an earlier version could, is the
    // same folder, and not a former one.
    CURRENT_USER
        .create(format!(
            r"Software\Classes\CLSID\{second}\Instance\InitPropertyBag"
        ))
        .unwrap()
        .set_string("TargetFolderPath", respelled(&b))
        .unwrap();
    assert!(entries.show(&b).unwrap().is_empty());
    assert_eq!(target(&second).as_deref(), b.to_str());
    entries.remove();
    assert_eq!(target(&second), None);
}

/// What was the vault folder keeps the user's things, and says that it isn't the vault.
#[test]
fn a_former_vault_folder_says_so_and_keeps_what_is_the_users() {
    let mut s = Setup::new("former");
    s.add("P.SLDPRT", "Parts", b"one");
    s.wait("the listing", || s.path(r"Parts\P.SLDPRT").exists());
    fs::create_dir(s.path("Mine")).unwrap();
    fs::write(s.path(r"Mine\notes.txt"), b"mine").unwrap();
    fs::create_dir(s.path("Empty of mine")).unwrap();
    // Made by the program, and holding something of the user's.
    fs::write(s.path(r"Parts\drawing notes.txt"), b"also mine").unwrap();
    s.stop();
    let new = s.dir.join("other");
    retire(&s.path(""), &new).unwrap();

    // What was only listed is gone. The user's things stay where they were.
    assert!(!s.path(r"Parts\P.SLDPRT").exists());
    assert_eq!(
        fs::read(s.path(r"Parts\drawing notes.txt")).unwrap(),
        b"also mine"
    );
    assert_eq!(fs::read(s.path(r"Mine\notes.txt")).unwrap(), b"mine");
    assert!(s.path("Empty of mine").is_dir());
    for folder in ["", "Parts"] {
        let note = s.path(folder).join(FORMER_NOTICE);
        assert!(
            fs::read_to_string(&note)
                .unwrap()
                .contains(new.to_str().unwrap())
        );
    }
    // Nothing is added to the user's own folders.
    for folder in ["Mine", "Empty of mine"] {
        assert!(!s.path(folder).join(FORMER_NOTICE).exists());
    }
    // Taken into use again, the notes go.
    s.start();
    s.wait("the listing", || s.path(r"Parts\P.SLDPRT").exists());
    assert!(!s.path(FORMER_NOTICE).exists() && !s.path("Parts").join(FORMER_NOTICE).exists());
}

impl Setup {
    /// Like `helper`, with something on its standard input.
    fn tell(&self, args: &[&str], input: &str) -> Value {
        let mut child = self.spawn_helper(args);
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
        let output = child.wait_with_output().unwrap();
        serde_json::from_slice(&output.stdout).unwrap()
    }

    fn spawn_helper(&self, args: &[&str]) -> Child {
        Command::new(env!("CARGO_BIN_EXE_pdm-helper"))
            .env("PDM_HELPER_SETTINGS", self.dir.join("helper.json"))
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap()
    }

    fn add_using(&self, name: &str, content: &[u8], uses: &[&str]) {
        let references = uses
            .iter()
            .map(|used| Reference {
                name: (*used).into(),
                version: None,
                quantity: 1,
                configuration: None,
            })
            .collect();
        let with = CheckIn {
            references: Some(references),
            ..CheckIn::default()
        };
        self.vault()
            .add(&self.actor("PC"), name, content, &with)
            .unwrap();
    }

    fn settings(&self) -> Value {
        let text = fs::read_to_string(self.dir.join("helper.json")).unwrap();
        serde_json::from_str(&text).unwrap()
    }

    /// Signs in as another, the way the file looks afterwards.
    fn use_key(&self, key: &str) {
        let old = self.settings();
        let new = json!({"server": old["server"], "key": key, "folder": old["folder"]});
        fs::write(self.dir.join("helper.json"), new.to_string()).unwrap();
    }
}

#[test]
fn signing_out_clears_only_unchanged_closed_copies() {
    let s = Setup::new("signout");
    s.add("P.SLDPRT", "", b"deep part");
    s.add_using("Sub.SLDASM", b"sub", &["P.SLDPRT"]);
    s.add_using("Top.SLDASM", b"top", &["Sub.SLDASM"]);
    for name in [
        "Loose.SLDPRT",
        "Changed.SLDPRT",
        "Open.SLDPRT",
        "Locked.SLDPRT",
    ] {
        s.add(name, "", name.as_bytes());
    }
    let all = [
        "P.SLDPRT",
        "Sub.SLDASM",
        "Top.SLDASM",
        "Loose.SLDPRT",
        "Changed.SLDPRT",
        "Open.SLDPRT",
        "Locked.SLDPRT",
    ];
    // Read, so that every copy is here and counted as the vault's.
    for name in all {
        let path = s.path(name);
        s.wait("the listing", || path.exists());
        fs::read(&path).unwrap();
    }
    s.a_while();
    let top = s.path("Top.SLDASM");
    let out = s.helper(&["check-out", top.to_str().unwrap()]);
    assert!(out.contains("\"ok\""), "{out}");
    let changed = s.path("Changed.SLDPRT");
    write_anyway(&changed, b"work that is nowhere else");
    working::set_writable(&changed, false).unwrap();
    fs::write(s.path("New.txt"), b"never added").unwrap();
    fs::write(s.path("~$Locked.SLDPRT"), b"k").unwrap();
    let open = fs::File::open(s.path("Open.SLDPRT")).unwrap();
    s.a_while();

    // With a file checked out, it says which first, and does nothing.
    let asked = s.tell(&["sign-out"], "{}");
    assert_eq!(asked["ok"]["held"], json!(["Top.SLDASM"]), "{asked}");
    assert_eq!(asked["ok"]["signed_out"], false);
    assert!(!online_only(&s.path("Loose.SLDPRT")));

    let done = s.tell(&["sign-out"], r#"{"confirmed":true}"#);
    assert_eq!(done["ok"]["signed_out"], true, "{done}");
    s.wait("clearing", || online_only(&s.path("Loose.SLDPRT")));
    s.a_while();
    for name in [
        "P.SLDPRT",
        "Sub.SLDASM",
        "Top.SLDASM",
        "Changed.SLDPRT",
        "Open.SLDPRT",
        "Locked.SLDPRT",
    ] {
        assert!(!online_only(&s.path(name)), "{name} was cleared: {done}");
    }
    assert_eq!(fs::read(&changed).unwrap(), b"work that is nowhere else");
    assert_eq!(fs::read(s.path("New.txt")).unwrap(), b"never added");
    assert!(!read_only(&top));
    // Once nothing has it open, it goes too.
    drop(open);
    s.wait("clearing the rest", || online_only(&s.path("Open.SLDPRT")));

    // Signed out: nothing is downloaded, and nothing else can be done.
    s.a_while();
    assert!(fs::read(s.path("Loose.SLDPRT")).is_err());
    assert!(online_only(&s.path("Loose.SLDPRT")));
    let session = s.tell(&["session"], "");
    assert_eq!(session["ok"]["signed_in"], false, "{session}");
    let refused = s.tell(&["search"], "x");
    assert_eq!(refused["signed_out"], true, "{refused}");
    assert_eq!(s.settings().get("sealed"), None);
}

#[test]
fn another_user_cannot_write_the_work_of_the_one_before() {
    let s = Setup::new("twousers");
    // Two users of the same computer, each with a password made here.
    let password = format!("{}-{:?}", std::process::id(), Instant::now());
    s.vault().revoke_key("PC").unwrap();
    for username in ["first", "second"] {
        let user = NewUser {
            username: username.into(),
            full_name: String::new(),
            password: password.clone(),
            groups: vec![2],
            initials: String::new(),
        };
        s.vault().add_user(&s.actor("PC"), &user).unwrap();
    }
    let sign_in = |username: &str| {
        let signed = s.vault().sign_in(username, &password, "PC", true).unwrap();
        s.use_key(&signed.key);
    };
    sign_in("first");
    s.add("P.SLDPRT", "", b"one");
    let p = s.path("P.SLDPRT");
    s.wait("the listing", || p.exists());
    let out = s.helper(&["check-out", p.to_str().unwrap()]);
    assert!(out.contains("\"ok\""), "{out}");
    fs::write(&p, b"half done").unwrap();
    sign_in("second");
    s.wait("protecting it", || read_only(&p));
    assert_eq!(fs::read(&p).unwrap(), b"half done");
    let refused = s.helper(&["undo-check-out", p.to_str().unwrap()]);
    assert!(refused.contains("\"error\""), "{refused}");

    sign_in("first");
    s.wait("giving it back", || !read_only(&p));
    assert_eq!(fs::read(&p).unwrap(), b"half done");
}

#[test]
fn a_sign_out_that_is_cut_short_leaves_every_file_whole_or_listed() {
    let mut s = Setup::new("cutshort");
    let names: Vec<String> = (0..30).map(|n| format!("F{n:02}.SLDPRT")).collect();
    for name in &names {
        s.add(name, "", name.as_bytes());
    }
    for name in &names {
        let path = s.path(name);
        s.wait("the listing", || path.exists());
        fs::read(&path).unwrap();
    }
    let held = s.path("F00.SLDPRT");
    s.wait("the copy", || !online_only(&held));
    let out = s.helper(&["check-out", held.to_str().unwrap()]);
    assert!(out.contains("\"ok\""), "{out}");
    fs::write(&held, b"half done").unwrap();
    s.a_while();

    let done = s.tell(&["sign-out"], r#"{"confirmed":true}"#);
    assert_eq!(done["ok"]["signed_out"], true, "{done}");
    // The program that clears is stopped as soon as it has begun.
    let end = Instant::now() + Duration::from_secs(15);
    while !names.iter().any(|name| online_only(&s.path(name))) && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(1));
    }
    s.stop();

    assert_eq!(fs::read(&held).unwrap(), b"half done");
    // Stopped anywhere: every file is what the vault has, or only listed.
    for name in &names[1..] {
        let path = s.path(name);
        if !online_only(&path) {
            assert_eq!(fs::read(&path).unwrap(), name.as_bytes(), "{name}");
        }
    }
    // Started again, it finishes.
    s.start();
    s.wait("finishing", || {
        names[1..].iter().all(|name| online_only(&s.path(name)))
    });
    assert_eq!(fs::read(&held).unwrap(), b"half done");
}

#[test]
fn folders_are_the_same_here_and_in_the_vault() {
    let mut s = Setup::new("folder-sync");
    s.add("P.SLDPRT", "Parts", b"one");
    s.wait("the listing", || s.path(r"Parts\P.SLDPRT").exists());
    let root = s.dir.join("vault");
    let has = |folder: &str| {
        Vault::open(&root)
            .unwrap()
            .folders()
            .unwrap()
            .iter()
            .any(|f| f == folder)
    };

    // Made here, also empty, and also inside one that holds files.
    fs::create_dir_all(s.path(r"Jigs\Drill")).unwrap();
    fs::create_dir(s.path(r"Parts\Spare")).unwrap();
    fs::create_dir(s.path("~$lock")).unwrap();
    s.wait("the folders in the vault", || {
        has("Jigs/Drill") && has("Parts/Spare")
    });
    assert!(!has("~$lock"));

    // Made in the vault, and removed there again.
    s.vault().make_folder("Empty/Sub").unwrap();
    s.wait("the folder from the vault", || {
        s.path(r"Empty\Sub").is_dir()
    });
    s.vault().remove_folder("Empty/Sub").unwrap();
    s.wait("its removal", || !s.path(r"Empty\Sub").exists());
    assert!(s.path("Empty").is_dir());

    // Renamed here while empty.
    s.a_while();
    fs::rename(s.path("Jigs"), s.path("Tools")).unwrap();
    s.wait("the new name", || has("Tools/Drill") && !has("Jigs"));
    s.a_while();
    assert!(!s.path("Jigs").exists());

    // Removed here.
    fs::remove_dir(s.path(r"Tools\Drill")).unwrap();
    s.wait("the removal in the vault", || !has("Tools/Drill"));
    s.a_while();
    assert!(!s.path(r"Tools\Drill").exists());

    // One with files of the vault stays where it is, whether or not the program knows better.
    assert!(fs::rename(s.path("Parts"), s.path("Other")).is_err());
    assert!(s.path(r"Parts\P.SLDPRT").exists());
    assert!(has("Parts"));

    // What was made while the program was not running is sent when it is.
    s.stop();
    fs::create_dir(s.path("Offline")).unwrap();
    s.start();
    s.wait("the folder made meanwhile", || has("Offline"));
}

/// The vault can be put back to an earlier copy, and the PC then has the only copy of what came after.
#[test]
fn signing_out_keeps_what_the_vault_no_longer_has() {
    let s = Setup::new("restored");
    s.add("P.SLDPRT", "", b"one");
    s.add("Q.SLDPRT", "", b"still there");
    let (p, q) = (s.path("P.SLDPRT"), s.path("Q.SLDPRT"));
    s.wait("the listing", || p.exists() && q.exists());
    let (folder, earlier) = (s.dir.join("vault"), s.dir.join("earlier"));
    s.vault().back_up(&earlier).unwrap();
    s.change("P.SLDPRT", b"two, newer");
    s.wait("the new version", || {
        fs::metadata(&p).is_ok_and(|about| about.len() == 10)
    });
    s.a_while();
    assert_eq!(fs::read(&p).unwrap(), b"two, newer");
    fs::read(&q).unwrap();
    s.a_while();
    let end = Instant::now() + Duration::from_secs(10);
    while fs::remove_dir_all(&folder).is_err() {
        assert!(Instant::now() < end, "the vault stays in use");
        std::thread::sleep(Duration::from_millis(5));
    }
    vault::Vault::restore(&earlier, &folder).unwrap();
    s.a_while();

    let done = s.tell(&["sign-out"], r#"{"confirmed":true}"#);
    assert_eq!(done["ok"]["clearing"], true, "{done}");
    s.wait("clearing the other", || online_only(&q));
    s.a_while();
    assert!(!online_only(&p));
    assert_eq!(fs::read(&p).unwrap(), b"two, newer");
}

#[test]
fn a_file_is_protected_after_a_check_in_whose_answer_was_lost() {
    let s = Setup::new("lostanswer");
    s.add("P.SLDPRT", "", b"one");
    let p = s.path("P.SLDPRT");
    s.wait("the listing", || p.exists());
    s.helper(&["check-out", p.to_str().unwrap()]);
    fs::write(&p, b"two").unwrap();
    s.a_while();
    assert!(!read_only(&p));
    let pc = s.actor("PC");
    let stored = s.vault();
    stored
        .check_in(&pc, "P.SLDPRT", &b"two"[..], &CheckIn::default())
        .unwrap();
    s.wait("the protection", || read_only(&p));
    let out = s.helper(&["check-out", p.to_str().unwrap()]);
    assert!(out.contains("\"ok\""), "{out}");
    s.a_while();
    assert!(!read_only(&p));

    // Work that isn't in the vault is never locked away, checked out or not.
    stored.undo_check_out(&pc, "P.SLDPRT", false).unwrap();
    fs::write(&p, b"three").unwrap();
    s.a_while();
    assert!(!read_only(&p));
}

#[test]
fn a_folder_with_work_stays_when_the_vault_cannot_be_asked() {
    for signed_out in [true, false] {
        let s = Setup::new(if signed_out { "away-key" } else { "away-net" });
        s.add("P.SLDPRT", "Parts", b"one");
        let p = s.path(r"Parts\P.SLDPRT");
        s.wait("the listing", || p.exists());
        s.helper(&["check-out", p.to_str().unwrap()]);
        fs::write(&p, b"my work").unwrap();
        s.a_while();
        let mut settings = s.settings();
        if signed_out {
            settings.as_object_mut().unwrap().remove("sealed");
        } else {
            settings["server"] = json!("http://127.0.0.1:1");
        }
        fs::write(s.dir.join("helper.json"), settings.to_string()).unwrap();
        // With other settings the program lets go of the folder and connects it again, and Windows
        // refuses nothing in between. It writes this once it is back.
        let back = if signed_out {
            "signed out"
        } else {
            "127.0.0.1:1"
        };
        s.wait("the new settings", || {
            fs::read_to_string(s.dir.join("helper.log")).is_ok_and(|log| log.contains(back))
        });
        assert!(fs::rename(s.path("Parts"), s.dir.join("gone")).is_err());
        assert_eq!(fs::read(&p).unwrap(), b"my work");
        // An empty one is nobody's loss.
        fs::create_dir(s.path("Empty")).unwrap();
        fs::remove_dir(s.path("Empty")).unwrap();
    }
}

#[test]
fn a_folder_name_from_the_server_stays_inside() {
    let s = Setup::new("badfolder");
    s.vault().make_folder("Zed").unwrap();
    let database = rusqlite::Connection::open(s.dir.join("vault").join("vault.db")).unwrap();
    database
        .execute(
            "UPDATE folders SET path = '../outside', name_key = '../outside' WHERE path = 'Zed'",
            [],
        )
        .unwrap();
    s.vault().make_folder("Good").unwrap();
    s.wait("the good folder", || s.path("Good").is_dir());
    s.a_while();
    assert!(!s.dir.join("outside").exists());
}

#[test]
fn the_state_is_shown_as_the_vault_calls_it() {
    let s = Setup::new("states");
    s.add("P.SLDPRT", "", b"one");
    check_and_approve(&s.vault(), &s.actor("PC"), "P.SLDPRT");
    let p = s.path("P.SLDPRT");
    s.wait("the listing", || p.exists());
    s.wait("the state", || status(&p).contains("Approved"));
}

impl Setup {
    /// The latest version is replaced from another computer, and what it held is cleaned away.
    fn replace(&self, name: &str, content: &[u8]) {
        let (vault, laptop) = (self.vault(), self.actor("LAPTOP"));
        vault.check_out(&laptop, name).unwrap();
        let latest = vault.file(name).unwrap().latest_version;
        let details = CheckIn::default();
        vault
            .overwrite(&laptop, name, latest, content, &details)
            .unwrap();
        std::thread::sleep(Duration::from_millis(5));
        assert_eq!(
            vault.clean_overwritten(Duration::from_millis(1)).unwrap(),
            1
        );
    }
}

#[test]
fn a_replaced_version_is_told_from_the_copy_that_is_here() {
    let s = Setup::new("replaced");
    for (name, content) in [("P.SLDPRT", b"p one"), ("Q.SLDPRT", b"q one")] {
        s.add(name, "", content);
    }
    let (p, q) = (s.path("P.SLDPRT"), s.path("Q.SLDPRT"));
    s.wait("the listing", || p.exists() && q.exists());
    assert_eq!(fs::read(&p).unwrap(), b"p one");
    s.replace("P.SLDPRT", b"p one, better");
    s.replace("Q.SLDPRT", b"q one, better");

    // One that is only listed stands for the new content.
    s.wait("the new size", || {
        fs::metadata(&q).is_ok_and(|m| m.len() == 13)
    });
    assert_eq!(fs::read(&q).unwrap(), b"q one, better");
    assert!(status(&q).is_empty() || !status(&q).contains("replaced"));

    // One that was downloaded is kept, is said to be old, and can't be thrown away by itself,
    // because the vault couldn't give it back.
    s.wait("the status", || {
        status(&p).contains("Version 1 as it was before it was replaced")
    });
    let done = Command::new("attrib").args(["+U", "-P"]).arg(&p).status();
    assert!(done.unwrap().success());
    s.a_while();
    assert!(!online_only(&p) && read_only(&p));
    assert_eq!(fs::read(&p).unwrap(), b"p one");
    let paths = json!([&p, &q]).to_string();
    let rows = &s.tell(&["overview"], &paths)["ok"];
    assert_eq!(
        (&rows[0]["local_version"], &rows[0]["replaced"]),
        (&json!(1), &json!(true))
    );
    assert_eq!(
        (&rows[1]["local_version"], &rows[1]["replaced"]),
        (&json!(1), &json!(false))
    );

    // Asked for, the latest takes its place.
    let answer = s.helper(&["open", "P.SLDPRT"]);
    assert!(answer.contains("\"ok\""), "{answer}");
    assert_eq!(fs::read(&p).unwrap(), b"p one, better");
    s.wait("the status to clear", || !status(&p).contains("replaced"));
}

/// The program lifts a file's protection to write its status, and puts it back. When a check-out came
/// in between, the file was left read-only, or could not be replaced: "Access is denied".
#[test]
fn a_check_out_and_the_status_wait_for_each_other() {
    let mut s = Setup::new("turns");
    s.add("P.SLDPRT", "", b"one");
    let p = s.path("P.SLDPRT");
    s.wait("the listing", || p.exists());
    assert_eq!(fs::read(&p).unwrap(), b"one");
    // Stopped while it writes the status, it would leave the file writable.
    s.a_while();
    s.stop();
    fs::remove_file(s.dir.join("helper.log")).unwrap();
    let turn = Turn::take();
    // Its first look writes the status of every file.
    s.start();
    let mut check_out = s.spawn_helper(&["check-out", p.to_str().unwrap()]);
    // Shorter than the other tests wait, because they take turns with this one.
    std::thread::sleep(Duration::from_millis(300));
    let log = fs::read_to_string(s.dir.join("helper.log")).unwrap_or_default();
    assert_eq!(log, "", "the first look was over");
    assert!(check_out.try_wait().unwrap().is_none());
    assert!(read_only(&p));
    drop(turn);
    let answer = check_out.wait_with_output().unwrap();
    let answer = String::from_utf8_lossy(&answer.stdout);
    assert!(answer.contains("\"ok\""), "{answer}");
    // Not even for a moment, because SOLIDWORKS opens it now.
    let end = Instant::now() + Duration::from_millis(500);
    while Instant::now() < end {
        assert!(!read_only(&p));
    }
}

/// The folder in the vault was listed under its old name just before.
#[test]
fn a_folder_renamed_during_a_look_at_the_vault_does_not_come_back() {
    let s = Setup::new("renamed");
    let folders = || s.vault().folders().unwrap();
    fs::create_dir_all(s.path(r"Jigs\Drill")).unwrap();
    s.wait("the folders in the vault", || {
        folders() == ["Jigs", "Jigs/Drill"]
    });
    s.a_while();
    // The program asks for the new folder after it has read which folders are here.
    let (from, to) = (s.path("Jigs"), s.path("Tools"));
    s.meanwhile("POST /api/v1/folders", move || {
        fs::rename(from, to).unwrap()
    });
    fs::create_dir(s.path("New folder")).unwrap();
    s.wait("the new name", || {
        folders() == ["New folder", "Tools", "Tools/Drill"]
    });
    s.a_while();
    assert!(!s.path("Jigs").exists());

    // As in Explorer, where a new folder gets its name a moment after it is made.
    let (from, to) = (s.path("Another"), s.path("Named"));
    s.meanwhile("POST /api/v1/folders", move || {
        fs::rename(from, to).unwrap()
    });
    fs::create_dir(s.path("Another")).unwrap();
    s.wait("the name it was given", || {
        folders() == ["Named", "New folder", "Tools", "Tools/Drill"]
    });
    s.a_while();
    assert!(!s.path("Another").exists());
    assert_eq!(folders(), ["Named", "New folder", "Tools", "Tools/Drill"]);
}

/// Checks a file in as the add-in does.
fn check_in(s: &Setup, path: &Path) -> Value {
    let request = json!({"file": path, "comment": "", "card": {}, "references": []});
    s.tell(&["check-in"], &request.to_string())
}

/// Whether a file is there at any moment of several looks at the vault.
fn appears(path: &Path) -> bool {
    let end = Instant::now() + Duration::from_millis(800);
    while Instant::now() < end {
        if path.exists() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    false
}

/// The vault has a new file at the top until the helper has said which folder it goes in.
#[test]
fn a_new_file_stays_in_its_folder_while_it_is_checked_in() {
    let s = Setup::new("stays");
    fs::create_dir_all(s.path("Jigs")).unwrap();
    let (new, top) = (s.path(r"Jigs\Note.txt"), s.path("Note.txt"));
    fs::write(&new, b"note").unwrap();
    let moved = Arc::new(Mutex::new(None));
    let (seen, at) = (moved.clone(), top.clone());
    s.meanwhile("/Note.txt/move", move || {
        *seen.lock().unwrap() = Some(appears(&at));
    });
    let answer = check_in(&s, &new);
    assert_eq!(answer["ok"]["warning"], Value::Null, "{answer}");
    assert_eq!(*moved.lock().unwrap(), Some(false));
    assert!(!appears(&top) && new.exists());
    assert!(read_only(&new));
}

/// The list is a moment old when a file's turn comes.
#[test]
fn a_file_is_not_moved_by_a_list_that_is_out_of_date() {
    let mut s = Setup::new("stale");
    s.add("P.SLDPRT", "", b"one");
    let p = s.path("P.SLDPRT");
    s.wait("the listing", || p.exists());
    assert_eq!(fs::read(&p).unwrap(), b"one");
    s.stop();
    s.vault()
        .move_to(&s.actor("PC"), "P.SLDPRT", "Jigs")
        .unwrap();
    let vault = s.vault();
    let pc = s.actor("PC");
    s.meanwhile("/P.SLDPRT/versions", move || {
        vault.move_to(&pc, "P.SLDPRT", "").unwrap();
    });
    s.start();
    s.wait("the look", || s.meanwhile.lock().unwrap().is_none());
    assert!(!appears(&s.path(r"Jigs\P.SLDPRT")));
    assert_eq!(fs::read(&p).unwrap(), b"one");
}

#[test]
fn a_save_while_a_check_in_is_stored_is_said_and_stays_writable() {
    let mut s = Setup::new("late-save");
    s.add("P.SLDPRT", "", b"one");
    let p = s.path("P.SLDPRT");
    s.wait("the listing", || p.exists());
    s.helper(&["check-out", p.to_str().unwrap()]);
    s.stop();
    fs::write(&p, b"two").unwrap();
    let late = p.clone();
    s.meanwhile("/P.SLDPRT/check-in", move || {
        // The few bytes of the upload have long been sent by then.
        std::thread::sleep(Duration::from_millis(700));
        fs::write(late, b"saved later").unwrap();
    });
    let answer = check_in(&s, &p);
    assert_eq!(answer["ok"]["version"], 2, "{answer}");
    let warning = answer["ok"]["warning"].as_str().unwrap_or_default();
    assert!(warning.contains("saved again"), "{answer}");
    assert_eq!(fs::read(&p).unwrap(), b"saved later");
    assert!(!read_only(&p));
}

/// SOLIDWORKS takes a file away for a moment when it saves.
#[test]
fn a_checked_out_file_gone_for_a_moment_keeps_its_place_free() {
    let s = Setup::new("saving");
    s.add("P.SLDPRT", "", b"one");
    let p = s.path("P.SLDPRT");
    s.wait("the listing", || p.exists());
    s.helper(&["check-out", p.to_str().unwrap()]);
    let taken = Arc::new(Mutex::new(None));
    let (seen, next, from) = (taken.clone(), s.meanwhile.clone(), p.clone());
    // Taken away before the folder is read, and looked for when the next look begins.
    s.meanwhile("/api/v1/files", move || {
        fs::remove_file(&from).unwrap();
        let look = move || *seen.lock().unwrap() = Some(from.exists());
        *next.lock().unwrap() = Some(("/api/v1/me", Box::new(look)));
    });
    s.wait("the next look", || taken.lock().unwrap().is_some());
    assert_eq!(*taken.lock().unwrap(), Some(false));
    // Really removed, it is listed again.
    s.wait("the listing", || p.exists());
    assert!(!read_only(&p));
}

#[test]
fn a_download_left_behind_is_removed_and_nothing_else() {
    let mut s = Setup::new("left-behind");
    s.add("P.SLDPRT", "", b"one");
    s.wait("the listing", || s.path("P.SLDPRT").exists());
    s.stop();
    let days = |n: u64| std::time::SystemTime::now() - Duration::from_secs(n * 24 * 60 * 60);
    let put = |name: &str, age: u64| {
        let path = s.path(name);
        fs::write(&path, b"part of a file").unwrap();
        let file = fs::File::options().write(true).open(&path).unwrap();
        file.set_modified(days(age)).unwrap();
        path
    };
    let left = put(".tmpPDMLite-aB3dE6", 2);
    let open = put(".tmpPDMLite-bB3dE6", 2);
    let stay = [
        put(".tmpPDMLite-cB3dE6", 0),
        put(".tmpaB3dE6", 2),
        put("tmpPDMLite-aB3dE6", 2),
        open.clone(),
    ];
    let in_use = fs::File::open(&open).unwrap();
    s.start();
    s.wait("the removal", || !left.exists());
    s.a_while();
    for path in stay {
        assert!(path.exists(), "{}", path.display());
    }
    drop(in_use);
}

#[test]
fn a_listed_file_says_that_the_program_is_not_running() {
    let mut s = Setup::new("not-running");
    s.add("P.SLDPRT", "", b"one");
    let p = s.path("P.SLDPRT");
    s.wait("the listing", || p.exists());
    s.stop();
    for args in [["open", "P.SLDPRT"], ["check-out", p.to_str().unwrap()]] {
        let answer = s.helper(&args);
        assert!(answer.contains("pdm-explorer"), "{answer}");
        assert!(answer.contains("isn't running"), "{answer}");
    }
}

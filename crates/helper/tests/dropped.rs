//! Files put into the vault folder add themselves. Runs the real background program against a real
//! server, each test in a folder of its own with its own settings file. Windows only.
#![cfg(windows)]

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::extract::Request;
use axum::http::StatusCode;
use axum::middleware::Next;
use axum::response::IntoResponse;
use serde_json::{Value, json};
use vault::{Actor, CheckIn, Vault};

/// How long a new file has to stay as it is, here.
const SETTLE: u64 = 600;

/// What goes wrong with the next upload.
#[derive(Default)]
enum Fault {
    #[default]
    None,
    /// The file is changed after it was sent and before it is stored.
    Changed(PathBuf),
    /// The server goes away with the file only halfway.
    GoneBefore,
    /// The file is stored, but the answer never arrives.
    AnswerLost,
    /// The program is stopped between the upload and marking the file read-only.
    Stopped,
}

#[derive(Default)]
struct Trouble {
    fault: Fault,
    /// While set, the server answers nothing.
    away: bool,
}

struct Setup {
    dir: PathBuf,
    trouble: Arc<Mutex<Trouble>>,
    program: Arc<Mutex<Option<Child>>>,
    _runtime: tokio::runtime::Runtime,
}

async fn hooked(
    trouble: Arc<Mutex<Trouble>>,
    program: Arc<Mutex<Option<Child>>>,
    request: Request,
    next: Next,
) -> axum::response::Response {
    if trouble.lock().unwrap().away {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    if !request.uri().path().ends_with("/add-dropped") {
        return next.run(request).await;
    }
    let fault = std::mem::take(&mut trouble.lock().unwrap().fault);
    match fault {
        Fault::None => next.run(request).await,
        Fault::Changed(path) => {
            let (parts, body) = request.into_parts();
            let body = axum::body::to_bytes(body, usize::MAX).await.unwrap();
            fs::write(path, b"changed on the way").unwrap();
            next.run(Request::from_parts(parts, Body::from(body))).await
        }
        // A panic closes the connection without an answer.
        Fault::GoneBefore => panic!("the server goes away, as the test asked"),
        Fault::AnswerLost => {
            next.run(request).await;
            panic!("the answer is lost, as the test asked")
        }
        Fault::Stopped => {
            let answer = next.run(request).await;
            if let Some(mut child) = program.lock().unwrap().take() {
                child.kill().unwrap();
                child.wait().unwrap();
            }
            answer
        }
    }
}

impl Setup {
    /// A vault and an empty folder. The program is started by `start`.
    fn new(name: &str) -> Self {
        // Named like the other Explorer tests' folders, so that their clearing up finds these too.
        let dir: PathBuf = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("explorer-dropped-{name}-{}", std::process::id()))
            .components()
            .collect();
        fs::create_dir_all(dir.join("folder")).unwrap();
        let root = dir.join("vault");
        Vault::create(&root).unwrap();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let listener = runtime
            .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
            .unwrap();
        let server = format!("http://{}", listener.local_addr().unwrap());
        let trouble = Arc::<Mutex<Trouble>>::default();
        let program = Arc::<Mutex<Option<Child>>>::default();
        let (hook, child) = (trouble.clone(), program.clone());
        let app = pdm_server::app(root).layer(axum::middleware::from_fn(
            move |request: Request, next: Next| hooked(hook.clone(), child.clone(), request, next),
        ));
        runtime.spawn(async move { axum::serve(listener, app).await });
        let s = Self {
            dir,
            trouble,
            program,
            _runtime: runtime,
        };
        let key = s.vault().add_key(&actor(), true).unwrap();
        let settings = json!({"server": server, "key": key, "folder": s.dir.join("folder")});
        fs::write(s.dir.join("helper.json"), settings.to_string()).unwrap();
        s
    }

    fn command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_pdm-explorer"));
        command
            .arg("--folder-only")
            .env("PDM_HELPER_SETTINGS", self.dir.join("helper.json"));
        command
    }

    /// Starts the program and waits until it has looked at the folder, so that what comes after is
    /// new to it.
    fn start(&self) {
        let child = self
            .command()
            .args(["--every", "100", "--settle", &SETTLE.to_string()])
            .spawn()
            .unwrap();
        *self.program.lock().unwrap() = Some(child);
        self.wait("the first look", || {
            self.dir.join("helper.added.json").exists()
        });
    }

    fn stop(&self) {
        if let Some(mut child) = self.program.lock().unwrap().take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    fn fault(&self, fault: Fault) {
        self.trouble.lock().unwrap().fault = fault;
    }

    fn away(&self, away: bool) {
        self.trouble.lock().unwrap().away = away;
    }

    fn vault(&self) -> Vault {
        Vault::open(&self.dir.join("vault")).unwrap()
    }

    fn path(&self, file: &str) -> PathBuf {
        self.dir.join("folder").join(file)
    }

    fn put(&self, file: &str, content: &[u8]) -> PathBuf {
        let path = self.path(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, content).unwrap();
        path
    }

    fn in_vault(&self, name: &str) -> bool {
        self.vault().file(name).is_ok()
    }

    /// Added, read-only and as it was.
    fn wait_added(&self, file: &str, content: &[u8]) {
        let path = self.path(file);
        let name = path.file_name().unwrap().to_str().unwrap().to_owned();
        self.wait(&format!("adding {file}"), || {
            self.in_vault(&name) && read_only(&path)
        });
        assert_eq!(fs::read(&path).unwrap(), content);
    }

    fn said(&self) -> String {
        let text = fs::read(self.dir.join("helper.tell.json")).unwrap_or_default();
        let notice: Value = serde_json::from_slice(&text).unwrap_or_default();
        notice["text"].as_str().unwrap_or_default().to_owned()
    }

    fn wait_said(&self, part: &str) {
        self.wait(&format!("saying {part:?}"), || self.said().contains(part));
    }

    /// Far longer than it takes, for when the computer is busy with other things.
    fn wait(&self, what: &str, done: impl Fn() -> bool) {
        let end = Instant::now() + Duration::from_secs(120);
        while !done() {
            if Instant::now() > end {
                let log = fs::read_to_string(self.dir.join("helper.log")).unwrap_or_default();
                panic!("{what} didn't happen. Said: {:?}. Log:\n{log}", self.said());
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// Long enough for a file to have been added, for checking that it is not.
    fn a_while(&self) {
        std::thread::sleep(Duration::from_millis(SETTLE * 3));
    }
}

impl Drop for Setup {
    fn drop(&mut self) {
        self.stop();
        let _ = self.command().arg("--remove").status();
        clear_read_only(&self.dir.join("folder"));
        let _ = fs::remove_dir_all(&self.dir);
    }
}

/// Read-only files can't be deleted on Windows.
fn clear_read_only(folder: &Path) {
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        if entry.path().is_dir() {
            clear_read_only(&entry.path());
        } else {
            let _ = working::set_writable(&entry.path(), true);
        }
    }
}

fn actor() -> Actor {
    Actor {
        user: "k".into(),
        computer: "PC".into(),
    }
}

fn read_only(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|about| about.permissions().readonly())
}

#[test]
fn new_files_are_added_where_they_lie_and_what_was_there_is_left() {
    let s = Setup::new("plain");
    s.put("old.txt", b"was here");
    s.put("Old folder/older.SLDPRT", b"was here too");
    s.start();

    let deep = "Projects/Bracket/Sketches";
    s.put(&format!("{deep}/note.txt"), b"three levels down");
    s.put(&format!("{deep}/part.SLDPRT"), b"a part");
    s.put("top.txt", b"at the top");
    s.wait_added(&format!("{deep}/note.txt"), b"three levels down");
    s.wait_added(&format!("{deep}/part.SLDPRT"), b"a part");
    s.wait_added("top.txt", b"at the top");

    let part = s.vault().file("part.SLDPRT").unwrap();
    assert_eq!(part.folder, deep);
    assert!(part.unread && part.checkout.is_none());
    let note = &s.vault().history("note.txt").unwrap()[0];
    assert_eq!(note.comment, "Added from File Explorer");
    assert!(!note.unread);
    s.wait_said("3 files added to the vault.");

    // What was there stays out, also after it is renamed or changed.
    fs::rename(s.path("old.txt"), s.path("Projects/renamed.txt")).unwrap();
    s.put("Old folder/older.SLDPRT", b"changed since");
    s.a_while();
    for name in ["old.txt", "renamed.txt", "older.SLDPRT"] {
        assert!(!s.in_vault(name), "{name}");
    }
    assert!(!read_only(&s.path("Projects/renamed.txt")));
    // And stays out after the program starts again, while what came meanwhile is added.
    s.stop();
    s.put("meanwhile.txt", b"while it was not running");
    s.start();
    s.wait_added("meanwhile.txt", b"while it was not running");
    assert!(!s.in_vault("renamed.txt"));
}

#[test]
fn only_finished_files_that_are_not_solidworks_or_passing_ones_are_added() {
    let s = Setup::new("finished");
    s.start();

    let mut copying = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(s.path("big.step"))
        .unwrap();
    copying.write_all(b"the first half, ").unwrap();
    let passing = [
        "~$report.docx",
        "a.tmp",
        "a.TEMP",
        "a.crdownload",
        "a.part",
        "a.partial",
        "a.bak",
        "a.swp",
        "Thumbs.db",
        "desktop.ini",
        ".tmpAb12",
    ];
    for name in passing {
        s.put(name, b"not for the vault");
    }
    s.put("empty.txt", b"");
    s.put("hidden.txt", b"hidden");
    let hidden = Command::new("attrib")
        .arg("+h")
        .arg(s.path("hidden.txt"))
        .status()
        .unwrap();
    assert!(hidden.success());
    // As SOLIDWORKS leaves it beside a file it has open.
    s.put("~$open.SLDPRT", b"lock");
    s.put("open.SLDPRT", b"being worked on");

    s.a_while();
    assert!(!s.in_vault("big.step"), "added while still being written");
    copying.write_all(b"the second").unwrap();
    drop(copying);
    s.wait_added("big.step", b"the first half, the second");

    // Closed again, a file that SOLIDWORKS had is still the add-in's.
    fs::remove_file(s.path("~$open.SLDPRT")).unwrap();
    s.a_while();
    for name in passing
        .iter()
        .chain(&["empty.txt", "hidden.txt", "open.SLDPRT"])
    {
        assert!(!s.in_vault(name), "{name}");
    }
    let _ = Command::new("attrib")
        .arg("-h")
        .arg(s.path("hidden.txt"))
        .status();
}

#[test]
fn a_name_the_vault_has_is_left_and_said_once() {
    let s = Setup::new("clash");
    let vault = s.vault();
    vault
        .add(&actor(), "A.txt", &b"the vault's"[..], &CheckIn::default())
        .unwrap();
    vault.move_to(&actor(), "A.txt", "Projects").unwrap();
    s.start();
    s.wait("listing A.txt", || s.path("Projects/A.txt").exists());

    let other = s.put("Elsewhere/a.txt", b"another one");
    s.wait_said("the vault already has that name, A.txt in Projects");
    fs::remove_file(s.dir.join("helper.tell.json")).unwrap();
    s.a_while();
    assert_eq!(s.said(), "");
    assert_eq!(fs::read(&other).unwrap(), b"another one");
    assert!(!read_only(&other));
    assert_eq!(vault.history("A.txt").unwrap().len(), 1);
}

#[test]
fn a_change_during_the_upload_and_a_server_that_goes_away_lose_nothing() {
    let s = Setup::new("away");
    s.start();

    let path = s.path("changed.txt");
    s.fault(Fault::Changed(path.clone()));
    s.put("changed.txt", b"as it was");
    s.wait_said("changed.txt was added, but changed meanwhile");
    assert_eq!(fs::read(&path).unwrap(), b"changed on the way");
    assert!(!read_only(&path));

    // Halfway: nothing is stored, and it goes again.
    s.fault(Fault::GoneBefore);
    s.put("halfway.txt", b"halfway");
    s.wait_added("halfway.txt", b"halfway");

    // Stored, but the answer is lost: the next look finds it there.
    s.fault(Fault::AnswerLost);
    s.put("unanswered.txt", b"unanswered");
    s.wait_added("unanswered.txt", b"unanswered");
    assert_eq!(s.vault().history("unanswered.txt").unwrap().len(), 1);

    // Away altogether: it waits, says so once, and is added when the server is back.
    s.away(true);
    s.put("later.txt", b"later");
    s.wait_said("1 new file in the vault folder will be added to the vault later");
    assert!(!read_only(&s.path("later.txt")));
    s.away(false);
    s.wait_added("later.txt", b"later");
    assert_eq!(s.said().matches("added to the vault later").count(), 1);
}

#[test]
fn a_stop_between_the_upload_and_read_only_is_seen_through() {
    let s = Setup::new("stopped");
    s.start();
    s.fault(Fault::Stopped);
    let path = s.put("Parts/a.txt", b"once");
    s.wait("the upload", || {
        s.in_vault("a.txt") && s.program.lock().unwrap().is_none()
    });
    assert!(!read_only(&path));

    s.start();
    s.wait_added("Parts/a.txt", b"once");
    assert_eq!(s.vault().history("a.txt").unwrap().len(), 1);
    s.wait_said("1 file added to the vault.");
}

#[test]
fn much_at_once_is_asked_about_first() {
    let s = Setup::new("many");
    s.start();
    let question = || -> Option<Value> {
        serde_json::from_slice(&fs::read(s.dir.join("helper.ask.json")).ok()?).ok()
    };
    let answer = |yes: bool| {
        let id = question().unwrap()["id"].clone();
        let answer = json!({"id": id, "yes": yes}).to_string();
        fs::write(s.dir.join("helper.answer.json"), answer).unwrap();
        s.wait("taking the answer", || question().is_none());
    };
    let many = |stem: &str| {
        for number in 0..101 {
            s.put(&format!("{stem}/{stem}{number}.txt"), b"one of many");
        }
    };

    many("no");
    s.wait("the question", || question().is_some());
    let text = question().unwrap()["text"].as_str().unwrap().to_owned();
    assert!(text.starts_with("101 files"), "{text}");
    s.a_while();
    assert!(!s.in_vault("no0.txt"));
    // Renamed while the question is open, and after it: still the same file, and still left.
    fs::rename(s.path("no/no1.txt"), s.path("no/renamed1.txt")).unwrap();
    s.a_while();
    answer(false);
    fs::rename(s.path("no/no2.txt"), s.path("renamed2.txt")).unwrap();
    s.a_while();
    assert!(!s.in_vault("no0.txt") && question().is_none());
    assert!(!s.in_vault("renamed1.txt") && !s.in_vault("renamed2.txt"));

    many("yes");
    s.wait("the next question", || question().is_some());
    answer(true);
    s.wait_added("yes/yes100.txt", b"one of many");
    s.wait_said("101 files added to the vault.");
    assert!(!s.in_vault("no100.txt"));
}

#[test]
fn switched_off_nothing_is_added_and_what_came_meanwhile_is_left() {
    let s = Setup::new("off");
    let switch = |on: bool| {
        let path = s.dir.join("helper.json");
        let mut settings: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        settings["add_new_files"] = json!(on);
        fs::write(path, settings.to_string()).unwrap();
    };
    s.start();
    switch(false);
    s.wait("switching off", || {
        !s.dir.join("helper.added.json").exists()
    });
    s.put("while off.txt", b"off");
    s.a_while();
    assert!(!s.in_vault("while off.txt"));

    switch(true);
    s.wait("switching on", || s.dir.join("helper.added.json").exists());
    s.put("after.txt", b"after");
    s.wait_added("after.txt", b"after");
    assert!(!s.in_vault("while off.txt"));
}

#[test]
fn another_server_gets_nothing_that_was_meant_for_the_first() {
    let s = Setup::new("first-server");
    let other = Setup::new("second-server");
    let read = |dir: &Path| -> Value {
        serde_json::from_slice(&fs::read(dir.join("helper.json")).unwrap()).unwrap()
    };
    s.start();
    s.away(true);
    s.put("for the first.txt", b"waiting");
    s.wait_said("will be added to the vault later");

    let mut settings = read(&s.dir);
    for field in ["server", "key"] {
        settings[field] = read(&other.dir)[field].clone();
    }
    settings.as_object_mut().unwrap().remove("sealed");
    s.stop();
    fs::write(s.dir.join("helper.json"), settings.to_string()).unwrap();
    s.start();
    s.wait("starting over", || {
        let state = fs::read_to_string(s.dir.join("helper.added.json")).unwrap_or_default();
        state.contains(settings["server"].as_str().unwrap())
    });
    s.put("for the second.txt", b"new");
    s.wait("adding to the second", || {
        other.in_vault("for the second.txt")
    });
    assert!(!other.in_vault("for the first.txt"));

    // What was written before the server was kept counts as another one's.
    s.stop();
    let path = s.dir.join("helper.added.json");
    let mut state: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    state.as_object_mut().unwrap().remove("server");
    fs::write(&path, state.to_string()).unwrap();
    s.put("meanwhile.txt", b"meanwhile");
    s.start();
    s.a_while();
    assert!(!other.in_vault("meanwhile.txt"));
}

#[test]
fn a_place_is_forgotten_once_its_file_is_gone_but_not_while_it_is_replaced() {
    let s = Setup::new("forget");
    s.put("saved.txt", b"was here");
    s.put("deleted.txt", b"was here as well");
    s.start();

    // As a program does that saves by taking the file away and writing it again.
    fs::remove_file(s.path("saved.txt")).unwrap();
    s.put("saved.txt", b"saved again");
    fs::remove_file(s.path("deleted.txt")).unwrap();
    s.a_while();
    assert!(!s.in_vault("saved.txt"));
    s.put("deleted.txt", b"a new file in the old place");
    s.wait_added("deleted.txt", b"a new file in the old place");
    assert!(!s.in_vault("saved.txt"));
}

#[test]
fn a_copy_of_a_left_file_is_added_and_the_file_itself_is_not_when_moved() {
    let s = Setup::new("copy");
    s.put("old.txt", b"was here");
    s.start();
    s.put("~$open.SLDPRT", b"lock");
    s.put("open.SLDPRT", b"being worked on");
    s.a_while();
    fs::remove_file(s.path("~$open.SLDPRT")).unwrap();

    // Copying keeps the size and the time written.
    fs::create_dir_all(s.path("Copies")).unwrap();
    fs::copy(s.path("old.txt"), s.path("Copies/copy.txt")).unwrap();
    s.wait_added("Copies/copy.txt", b"was here");
    assert!(!s.in_vault("old.txt"));

    // Moved, what SOLIDWORKS had and what was there are still left, also with a folder.
    fs::create_dir_all(s.path("Moved")).unwrap();
    fs::rename(s.path("open.SLDPRT"), s.path("Moved/open.SLDPRT")).unwrap();
    fs::rename(s.path("old.txt"), s.path("Moved/older.txt")).unwrap();
    s.a_while();
    fs::rename(s.path("Moved"), s.path("Moved again")).unwrap();
    s.a_while();
    assert!(!s.in_vault("open.SLDPRT") && !s.in_vault("older.txt"));
}

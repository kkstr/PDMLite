//! Runs the real helper against a real server, the way the add-in does.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

use axum::response::IntoResponse;

use serde_json::{Value, json};
use tempfile::TempDir;
use vault::{Action, Actor, FileInfo, Vault};

/// A connection that fails once the server has done what one request asked.
#[derive(Default)]
struct Trouble {
    /// The path of that request ends like this.
    after: Option<&'static str>,
    /// Its own answer is lost.
    lose_it: bool,
    /// And so are all answers from then on.
    then_quiet: bool,
    quiet: bool,
    /// Answers as a server from before users and workflows.
    older: bool,
    /// Answers as a server from before a version could be replaced.
    adds_only: bool,
    /// Answers as a server from before jobs could be given back.
    keeps_jobs: bool,
}

struct Setup {
    trouble: Arc<Mutex<Trouble>>,
    dir: TempDir,
    server: String,
    _runtime: tokio::runtime::Runtime,
}

fn start() -> Setup {
    let dir = TempDir::new().unwrap();
    let root = dir.path().join("vault");
    Vault::create(&root).unwrap();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let listener = runtime
        .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
        .unwrap();
    let server = format!("http://{}", listener.local_addr().unwrap());
    let trouble = Arc::<Mutex<Trouble>>::default();
    let hook = trouble.clone();
    let app = pdm_server::app(root).layer(axum::middleware::from_fn(
        move |request: axum::extract::Request, next: axum::middleware::Next| {
            let hook = hook.clone();
            async move {
                let path = request.uri().path().to_owned();
                if path.ends_with("/give-back") && hook.lock().unwrap().keeps_jobs {
                    return axum::http::StatusCode::NOT_FOUND.into_response();
                }
                if path.ends_with("/overwrite") && hook.lock().unwrap().adds_only {
                    return axum::http::StatusCode::NOT_FOUND.into_response();
                }
                let answer = next.run(request).await;
                let mut trouble = hook.lock().unwrap();
                let mut lose = trouble.quiet;
                if trouble.after.is_some_and(|end| path.ends_with(end)) {
                    trouble.after = None;
                    trouble.quiet = trouble.then_quiet;
                    lose |= trouble.lose_it;
                }
                if lose {
                    // What is left of an answer that was cut off.
                    return "{".into_response();
                }
                if trouble.older && path.ends_with("/me") {
                    return axum::Json(json!({"user": "k", "computer": "PC"})).into_response();
                }
                if trouble.older && path.ends_with("/transitions") {
                    return axum::http::StatusCode::NOT_FOUND.into_response();
                }
                answer
            }
        },
    ));
    runtime.spawn(async move { axum::serve(listener, app).await });
    let s = Setup {
        trouble,
        dir,
        server,
        _runtime: runtime,
    };
    for computer in ["PC", "LAPTOP"] {
        let reply = s.ask(
            computer,
            &["setup"],
            // Windows PowerShell puts this mark in front of what it pipes.
            &format!("\u{feff}{}", s.settings(computer, &s.key(computer))),
        );
        assert_eq!(reply["ok"]["computer"], computer, "{reply}");
    }
    s
}

impl Setup {
    fn vault(&self) -> Vault {
        Vault::open(&self.dir.path().join("vault")).unwrap()
    }

    fn key(&self, computer: &str) -> String {
        let actor = Actor {
            user: "k".into(),
            computer: computer.into(),
        };
        self.vault().add_key(&actor, true).unwrap()
    }

    fn folder(&self, computer: &str) -> PathBuf {
        self.dir.path().join(computer)
    }

    fn settings(&self, computer: &str, key: &str) -> String {
        json!({"server": self.server, "key": key, "folder": self.folder(computer)}).to_string()
    }

    fn ask(&self, computer: &str, args: &[&str], input: &str) -> Value {
        let mut child = Command::new(env!("CARGO_BIN_EXE_pdm-helper"))
            .env(
                "PDM_HELPER_SETTINGS",
                self.dir.path().join(format!("{computer}.json")),
            )
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        // A program that refuses without reading may be gone before this is written.
        let written = child.stdin.take().unwrap().write_all(input.as_bytes());
        if let Err(e) = written {
            assert_eq!(e.kind(), std::io::ErrorKind::BrokenPipe, "{e}");
        }
        let output = child.wait_with_output().unwrap();
        let answer: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(
            output.status.success(),
            answer.get("ok").is_some(),
            "{answer}"
        );
        answer
    }

    /// One of the actions that take a local file.
    fn on(&self, computer: &str, action: &[&str], file: &str) -> Value {
        let path = self.folder(computer).join(file);
        let mut args = vec![action[0], path.to_str().unwrap()];
        args.extend(&action[1..]);
        self.ask(computer, &args, "")
    }

    fn check_in(&self, computer: &str, file: &str, uses: &[&str], card: Value) -> Value {
        let folder = self.folder(computer);
        let references: Vec<_> = uses
            .iter()
            .map(|used| json!({"file": folder.join(used), "quantity": 2}))
            .collect();
        let request = json!({"file": folder.join(file), "comment": "æ", "card": card, "references": references});
        self.ask(computer, &["check-in"], &request.to_string())
    }

    /// `more` goes into the request, or replaces what is there.
    fn overwrite(&self, computer: &str, file: &str, version: u32, more: Value) -> Value {
        let mut request = json!({"file": self.folder(computer).join(file), "comment": "better",
            "card": {}, "references": [], "version": version});
        let more = more.as_object().unwrap().clone();
        request.as_object_mut().unwrap().extend(more);
        self.ask(computer, &["overwrite"], &request.to_string())
    }

    /// The overview's row about one file.
    fn row(&self, computer: &str, file: &str) -> Value {
        let paths = json!([self.folder(computer).join(file)]).to_string();
        self.ask(computer, &["overview"], &paths)["ok"][0].clone()
    }

    fn overwritable(&self, computer: &str, file: &str) -> Value {
        let paths = json!([self.folder(computer).join(file)]).to_string();
        self.ask(computer, &["overwritable"], &paths)["ok"][0].clone()
    }

    fn write(&self, computer: &str, file: &str, content: &str) {
        fs::write(self.folder(computer).join(file), content).unwrap();
    }

    fn read(&self, computer: &str, file: &str) -> String {
        fs::read_to_string(self.folder(computer).join(file)).unwrap()
    }
}

fn read_only(path: &Path) -> bool {
    fs::metadata(path).unwrap().permissions().readonly()
}

#[track_caller]
fn refused(answer: &Value, reason: &str) {
    let error = answer["error"]
        .as_str()
        .unwrap_or_else(|| panic!("{answer}"));
    assert!(error.contains(reason), "{error}");
}

#[test]
fn two_computers_share_a_part_and_an_assembly() {
    let s = start();
    s.write("PC", "Pært 1.SLDPRT", "one");
    s.write("PC", "A.SLDASM", "asm");
    let status = s.on("PC", &["status"], "Pært 1.SLDPRT");
    assert_eq!(
        status["ok"],
        json!({"in_vault": false, "working_revision": 0})
    );
    refused(
        &s.check_in("PC", "A.SLDASM", &["Pært 1.SLDPRT"], json!({})),
        "not in the vault",
    );

    let added = s.check_in("PC", "Pært 1.SLDPRT", &[], json!({"Material": "S355"}));
    assert_eq!(added["ok"]["part_number"], "P-00001", "{added}");
    assert!(read_only(&s.folder("PC").join("Pært 1.SLDPRT")));
    assert_eq!(
        s.check_in("PC", "A.SLDASM", &["Pært 1.SLDPRT"], json!({}))["ok"]["version"],
        1
    );

    let opened = s.ask("LAPTOP", &["open", "a.sldasm"], "");
    assert_eq!(opened["ok"]["fetched"], 2, "{opened}");
    assert!(opened["ok"]["path"].as_str().unwrap().ends_with("A.SLDASM"));
    assert_eq!(s.read("LAPTOP", "Pært 1.SLDPRT"), "one");

    assert_eq!(
        s.on("PC", &["check-out"], "Pært 1.SLDPRT")["ok"]["version"],
        1
    );
    refused(
        &s.on("LAPTOP", &["check-out"], "Pært 1.SLDPRT"),
        "checked out by k on PC",
    );
    s.write("PC", "Pært 1.SLDPRT", "two");
    let status = s.on("PC", &["status"], "Pært 1.SLDPRT");
    assert_eq!(
        (&status["ok"]["held_here"], &status["ok"]["local_version"]),
        (&json!(true), &Value::Null)
    );
    assert_eq!(
        s.on("LAPTOP", &["status"], "Pært 1.SLDPRT")["ok"]["held_here"],
        false
    );
    // Opening the assembly again keeps the part that is being worked on.
    assert_eq!(s.ask("PC", &["open", "A.SLDASM"], "")["ok"]["fetched"], 1);
    assert_eq!(s.read("PC", "Pært 1.SLDPRT"), "two");
    s.check_in("PC", "Pært 1.SLDPRT", &[], json!({"Material": ""}));

    // The laptop still has version 1, and gets the new one when it checks out.
    assert_eq!(
        s.on("LAPTOP", &["status"], "Pært 1.SLDPRT")["ok"]["local_version"],
        1
    );
    refused(
        &s.on("LAPTOP", &["change-state", "release"], "Pært 1.SLDPRT"),
        "not the latest",
    );
    assert_eq!(
        s.on("LAPTOP", &["check-out"], "Pært 1.SLDPRT")["ok"]["version"],
        2
    );
    assert_eq!(s.read("LAPTOP", "Pært 1.SLDPRT"), "two");
    assert!(!read_only(&s.folder("LAPTOP").join("Pært 1.SLDPRT")));
    assert_eq!(
        s.on("LAPTOP", &["undo-check-out"], "Pært 1.SLDPRT")["ok"]["has_changes"],
        false
    );
    assert!(read_only(&s.folder("LAPTOP").join("Pært 1.SLDPRT")));

    let used = s.vault().references("A.SLDASM", None).unwrap();
    assert_eq!((used[0].version, used[0].quantity), (1, 2));
    assert!(
        s.vault()
            .card("Pært 1.SLDPRT", None)
            .unwrap()
            .fields
            .is_empty()
    );
    assert_eq!(s.vault().history("A.SLDASM").unwrap()[0].comment, "æ");
}

fn pc() -> Actor {
    Actor {
        user: "k".into(),
        computer: "PC".into(),
    }
}

/// Checks or finishes a file, giving what that asks for.
fn sign(vault: &Vault, actor: &Actor, name: &str, step: &str, key: &'static str) -> FileInfo {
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
        .unwrap()
}

/// What has to come before a file in work can be released.
fn check_and_approve(vault: &Vault, actor: &Actor, name: &str) {
    sign(vault, actor, name, "Checked", "check");
    sign(vault, actor, name, "Approved", "approve");
}

#[test]
fn the_working_revision_is_the_one_a_release_will_give() {
    let s = start();
    s.write("PC", "P.SLDPRT", "one");
    s.check_in("PC", "P.SLDPRT", &[], json!({}));
    let mut shown = Vec::new();
    for action in [
        "release",
        "minor-edit",
        "finish-minor-edit",
        "new-revision",
        "release",
    ] {
        let before = s.on("PC", &["status"], "P.SLDPRT")["ok"]["working_revision"].clone();
        let after = if action == "finish-minor-edit" {
            // It asks who checked and when, which this command has no way to give.
            refused(
                &s.on("PC", &["change-state", action], "P.SLDPRT"),
                "Checked by is missing",
            );
            let actor = pc();
            let done = sign(&s.vault(), &actor, "P.SLDPRT", "Checked", action);
            json!(done.revision)
        } else {
            if action == "release" {
                check_and_approve(&s.vault(), &pc(), "P.SLDPRT");
            }
            s.on("PC", &["change-state", action], "P.SLDPRT")["ok"]["revision"].clone()
        };
        if action == "release" {
            assert_eq!(before, after);
        }
        shown.push(after);
    }
    assert_eq!(json!(shown), json!([0, 0, 0, 0, 1]));
    refused(
        &s.on("PC", &["change-state", "delete"], "P.SLDPRT"),
        "not something",
    );
}

#[test]
fn an_overview_covers_many_files_at_once() {
    let s = start();
    for file in ["P.SLDPRT", "Q.SLDPRT", "A.SLDASM", "New.SLDPRT"] {
        s.write("PC", file, file);
    }
    s.check_in("PC", "P.SLDPRT", &[], json!({"Material": "S355"}));
    s.check_in("PC", "Q.SLDPRT", &[], json!({}));
    s.check_in("PC", "A.SLDASM", &["P.SLDPRT"], json!({}));
    s.on("PC", &["check-out"], "P.SLDPRT");
    s.write("PC", "P.SLDPRT", "changed");

    let folder = s.folder("PC");
    let names = [
        "A.SLDASM",
        "P.SLDPRT",
        "New.SLDPRT",
        "Q.SLDPRT",
        "Gone.SLDPRT",
    ];
    let paths: Vec<_> = names.iter().map(|name| folder.join(name)).collect();
    let rows = s.ask("PC", &["overview"], &json!(paths).to_string())["ok"].clone();
    let column = |name: &str| -> Vec<Value> {
        let rows = rows.as_array().unwrap().iter();
        rows.map(|row| row[name].clone()).collect()
    };
    assert_eq!(
        json!(column("in_vault")),
        json!([true, true, false, true, false])
    );
    assert_eq!(
        json!(column("held_here")),
        json!([false, true, null, false, null])
    );
    assert_eq!(
        json!(column("local_version")),
        json!([1, null, null, 1, null])
    );
    assert_eq!(
        json!(column("missing")),
        json!([false, false, false, false, true])
    );

    let details = s.ask("PC", &["details", "P.SLDPRT"], "")["ok"].clone();
    assert_eq!(details["card"]["fields"]["Material"], "S355");
    assert_eq!(details["versions"][0]["number"], 1);
    assert_eq!(details["where_used"][0]["name"], "A.SLDASM");
    refused(
        &s.ask("PC", &["details", "New.SLDPRT"], ""),
        "not in the vault",
    );
}

#[test]
fn a_renamed_part_takes_its_assembly_along() {
    let s = start();
    s.write("PC", "Old.SLDPRT", "part");
    s.write("PC", "Old.SLDDRW", "drawing of Old");
    s.write("PC", "A.SLDASM", "asm with Old");
    s.check_in("PC", "Old.SLDPRT", &[], json!({}));
    s.check_in("PC", "Old.SLDDRW", &["Old.SLDPRT"], json!({}));
    s.check_in("PC", "A.SLDASM", &["Old.SLDPRT"], json!({}));
    s.ask("LAPTOP", &["open", "A.SLDASM"], "");

    let about = s.ask("PC", &["relocation", "old.sldprt"], "")["ok"].clone();
    assert_eq!(about["file"]["name"], "Old.SLDPRT");
    assert_eq!(about["drawing"]["name"], "Old.SLDDRW");
    assert_eq!(about["folders"], json!([""]));
    let names = |list: &Value| -> Vec<Value> {
        let list = list.as_array().unwrap().iter();
        list.map(|item| item["name"].clone()).collect()
    };
    assert_eq!(names(&about["users"]), ["A.SLDASM", "Old.SLDDRW"]);

    let moves = json!([
        {"name": "Old.SLDPRT", "new_name": "Nytt.SLDPRT", "folder": "Jigs/Drill"},
        {"name": "Old.SLDDRW", "new_name": "Nytt.SLDDRW", "folder": "Jigs/Drill"},
    ]);
    let request = json!({ "moves": moves }).to_string();
    let prepare = || s.ask("PC", &["prepare-relocation"], &request);

    // Work in progress stops it, and is all named at once.
    s.on("PC", &["check-out"], "Old.SLDPRT");
    working::set_writable(&s.folder("PC").join("A.SLDASM"), true).unwrap();
    s.write("PC", "A.SLDASM", "changed");
    refused(&prepare(), "Old.SLDPRT is checked out by k on PC\n");
    refused(&prepare(), "A.SLDASM has changes that are not in the vault");
    s.on("PC", &["undo-check-out"], "Old.SLDPRT");
    s.write("PC", "A.SLDASM", "asm with Old");
    working::set_writable(&s.folder("PC").join("A.SLDASM"), false).unwrap();

    let prepared = prepare()["ok"].clone();
    let new = s.folder("PC").join("Jigs").join("Drill");
    assert_eq!(prepared["moves"][0]["to"], json!(new.join("Nytt.SLDPRT")));
    assert_eq!(names(&prepared["users"]), ["A.SLDASM", "Old.SLDDRW"]);
    let mut users = Vec::new();
    for user in prepared["users"].as_array().unwrap() {
        // What SOLIDWORKS does to the paths inside the files.
        let copy = user["copy"].as_str().unwrap();
        let text = fs::read_to_string(copy).unwrap();
        fs::write(copy, text.replace("Old", "Nytt")).unwrap();
        users.push(json!({"name": user["name"], "version": user["version"], "copy": copy}));
    }
    let request = json!({"moves": moves, "users": users}).to_string();
    let done = s.ask("PC", &["relocate"], &request);
    assert_eq!(done["ok"]["problems"], json!([]), "{done}");
    assert_eq!(done["ok"]["path"], json!(new.join("Nytt.SLDPRT")));
    fs::remove_dir_all(prepared["staging"].as_str().unwrap()).unwrap();

    // Everything on this computer followed, and is what the vault has.
    assert!(!s.folder("PC").join("Old.SLDPRT").exists());
    for (file, content) in [
        ("Jigs/Drill/Nytt.SLDPRT", "part"),
        ("Jigs/Drill/Nytt.SLDDRW", "drawing of Nytt"),
        ("A.SLDASM", "asm with Nytt"),
    ] {
        assert_eq!(s.read("PC", file), content);
        assert!(read_only(&s.folder("PC").join(file)));
        let version = s.on("PC", &["status"], file)["ok"].clone();
        assert_eq!(version["local_version"], version["file"]["latest_version"]);
    }
    let used = s.vault().references("A.SLDASM", None).unwrap();
    assert_eq!(
        (used[0].name.as_str(), used[0].quantity),
        ("Nytt.SLDPRT", 2)
    );

    // The other computer gets the new names, and can't check in under the old one.
    let opened = s.ask("LAPTOP", &["open", "A.SLDASM"], "");
    assert_eq!(opened["ok"]["fetched"], 2, "{opened}");
    assert_eq!(s.read("LAPTOP", "Jigs/Drill/Nytt.SLDPRT"), "part");
    let old = s.folder("LAPTOP").join("Old.SLDPRT");
    let row = s.ask("LAPTOP", &["overview"], &json!([old]).to_string())["ok"][0].clone();
    assert_eq!(row["file"]["name"], "Nytt.SLDPRT");
    refused(
        &s.on("LAPTOP", &["check-out"], "Old.SLDPRT"),
        "is now called",
    );
}

impl Setup {
    fn trouble(&self, after: &'static str, lose_it: bool, then_quiet: bool) {
        *self.trouble.lock().unwrap() = Trouble {
            after: Some(after),
            lose_it,
            then_quiet,
            quiet: false,
            older: false,
            keeps_jobs: false,
            adds_only: false,
        };
    }

    fn holder(&self, file: &str) -> Option<String> {
        let found = self.vault().file(file).unwrap();
        found.checkout.map(|checkout| checkout.computer)
    }
}

/// A part that is in the vault and on this computer.
fn with_a_part() -> Setup {
    let s = start();
    s.write("PC", "P.SLDPRT", "one");
    let reply = s.check_in("PC", "P.SLDPRT", &[], json!({}));
    assert_eq!(reply["ok"]["version"], 1, "{reply}");
    s
}

#[test]
fn a_check_out_whose_answer_is_lost_is_looked_up() {
    let s = with_a_part();
    s.trouble("/check-out", true, false);
    let reply = s.on("PC", &["check-out"], "P.SLDPRT");
    assert_eq!(reply["ok"]["version"], 1, "{reply}");
    assert_eq!(s.holder("P.SLDPRT").as_deref(), Some("PC"));
    assert!(!read_only(&s.folder("PC").join("P.SLDPRT")));
}

#[test]
fn an_undo_whose_answer_is_lost_is_looked_up() {
    let s = with_a_part();
    s.on("PC", &["check-out"], "P.SLDPRT");
    s.trouble("/undo-check-out", true, false);
    let reply = s.on("PC", &["undo-check-out"], "P.SLDPRT");
    assert_eq!(reply["ok"]["has_changes"], false, "{reply}");
    assert_eq!(s.holder("P.SLDPRT"), None);
    assert!(read_only(&s.folder("PC").join("P.SLDPRT")));
}

#[test]
fn an_undo_is_not_failed_by_a_server_that_goes_quiet_afterwards() {
    let s = with_a_part();
    s.on("PC", &["check-out"], "P.SLDPRT");
    s.write("PC", "P.SLDPRT", "two");
    s.trouble("/undo-check-out", false, true);
    let reply = s.on("PC", &["undo-check-out"], "P.SLDPRT");
    assert_eq!(reply["ok"]["has_changes"], true, "{reply}");
    assert_eq!(s.holder("P.SLDPRT"), None);
}

#[test]
fn an_undo_that_cannot_be_looked_up_says_so() {
    let s = with_a_part();
    s.on("PC", &["check-out"], "P.SLDPRT");
    s.trouble("/undo-check-out", true, true);
    let reply = s.on("PC", &["undo-check-out"], "P.SLDPRT");
    refused(&reply, "whether P.SLDPRT is checked out to you isn't known");
}

#[test]
fn unsaved_work_is_never_overwritten() {
    let s = start();
    s.write("PC", "P.SLDPRT", "one");
    s.check_in("PC", "P.SLDPRT", &[], json!({}));
    s.write("LAPTOP", "P.SLDPRT", "something else");
    refused(
        &s.ask("LAPTOP", &["open", "P.SLDPRT"], ""),
        "not in the vault",
    );
    refused(
        &s.on("LAPTOP", &["check-out"], "P.SLDPRT"),
        "not in the vault",
    );
    assert_eq!(s.read("LAPTOP", "P.SLDPRT"), "something else");
    assert!(s.vault().file("P.SLDPRT").unwrap().checkout.is_none());
}

#[test]
fn a_missing_copy_is_not_a_changed_one() {
    let s = start();
    s.write("PC", "P.SLDPRT", "one");
    s.check_in("PC", "P.SLDPRT", &[], json!({}));
    s.on("PC", &["check-out"], "P.SLDPRT");
    fs::remove_file(s.folder("PC").join("P.SLDPRT")).unwrap();
    let answer = s.on("PC", &["undo-check-out"], "P.SLDPRT");
    assert_eq!(answer["ok"]["has_changes"], false, "{answer}");
    assert!(s.vault().file("P.SLDPRT").unwrap().checkout.is_none());
}

#[test]
fn settings_are_only_saved_when_they_work() {
    let s = start();
    refused(
        &s.ask("PC", &["setup"], &s.settings("PC", "pdm_wrong")),
        "key",
    );
    let unreachable = json!({"server": "http://127.0.0.1:1", "key": "x", "folder": s.folder("PC")});
    refused(
        &s.ask("PC", &["setup"], &unreachable.to_string()),
        "can't be reached",
    );
    let settings = s.ask("PC", &["settings"], "");
    assert_eq!(settings["ok"]["server"], s.server);
    assert!(settings["ok"].get("key").is_none());
    assert_eq!(s.ask("PC", &["search"], "nothing")["ok"], json!([]));
    refused(&s.ask("NEW", &["search"], ""), "isn't connected");
}

#[test]
fn doubled_slashes_in_the_folder_are_tidied() {
    let s = start();
    let slash = std::path::MAIN_SEPARATOR_STR;
    let folder = s.folder("PC").to_str().unwrap().to_owned();
    let typed = format!("{}{slash}{slash}PC{slash}", s.dir.path().display());
    // Without a key, the one in use is kept.
    let request = json!({"server": s.server, "folder": typed});
    let reply = s.ask("PC", &["setup"], &request.to_string());
    assert_eq!(reply["ok"]["computer"], "PC", "{reply}");
    assert_eq!(s.ask("PC", &["settings"], "")["ok"]["folder"], folder);

    // Also when an earlier version saved it as it was typed.
    let file = s.dir.path().join("PC.json");
    let mut saved: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    assert_eq!(saved["folder"], folder);
    saved["folder"] = json!(typed);
    fs::write(&file, saved.to_string()).unwrap();
    assert_eq!(s.ask("PC", &["settings"], "")["ok"]["folder"], folder);
}

/// Made as the test runs, so that no password is ever written down.
fn a_password() -> String {
    format!("{:?}", std::time::Instant::now())
}

impl Setup {
    fn account(&self) -> String {
        let password = a_password();
        self.vault().set_password("owner", &password).unwrap();
        password
    }

    fn settings_file(&self, computer: &str) -> String {
        fs::read_to_string(self.dir.path().join(format!("{computer}.json"))).unwrap()
    }

    /// Runs `setup` for the computer whose settings these are, signing in under `name`.
    fn sign_in(&self, computer: &str, password: &str, name: Option<&str>) -> Value {
        let request = json!({"server": self.server, "folder": self.folder(computer),
            "username": "owner", "password": password, "computer": name});
        self.ask(computer, &["setup"], &request.to_string())
    }

    fn connected(&self, computer: &str) -> bool {
        self.ask(computer, &["overview"], "[]")["ok"].is_array()
    }
}

#[test]
fn signing_in_saves_a_key_and_not_the_password() {
    let s = start();
    let password = s.account();
    let reply = s.sign_in("NEW", &password, Some("NEW-PC"));
    assert_eq!(
        reply["ok"],
        json!({"user": "owner", "computer": "NEW-PC"}),
        "{reply}"
    );
    assert!(s.connected("NEW"));
    let saved = s.settings_file("NEW");
    // The key is there, sealed where Windows can do that.
    assert!(saved.contains("NEW-PC"));
    assert_eq!(saved.contains("pdm_"), !cfg!(windows));
    assert!(!saved.contains(&password) && !saved.contains("owner"));

    // Without a username, password or key, the sign-in stays and only the folder changes.
    let moved = s.dir.path().join("moved");
    let request = json!({"server": format!("{}/", s.server), "folder": moved});
    let reply = s.ask("NEW", &["setup"], &request.to_string());
    assert_eq!(reply["ok"]["computer"], "NEW-PC", "{reply}");
    assert!(moved.is_dir() && s.connected("NEW"));

    // The key in use is never sent to another server.
    let request = json!({"server": "http://127.0.0.1:1", "folder": moved});
    refused(
        &s.ask("NEW", &["setup"], &request.to_string()),
        "username and password",
    );
    // A wrong password changes nothing.
    let before = s.settings_file("NEW");
    refused(
        &s.sign_in("NEW", "not the password", None),
        "username or password",
    );
    assert_eq!(s.settings_file("NEW"), before);
}

#[test]
fn a_computer_keeps_its_name_and_check_outs_when_it_changes_to_signing_in() {
    let s = with_a_part();
    s.on("PC", &["check-out"], "P.SLDPRT");
    let password = s.account();
    // As saved before computer names were kept.
    let old: Value = serde_json::from_str(&s.settings_file("PC")).unwrap();
    let mut old = old;
    old.as_object_mut().unwrap().remove("computer");
    fs::write(s.dir.path().join("PC.json"), old.to_string()).unwrap();

    refused(&s.sign_in("PC", &password, None), "key-revoke");
    assert!(s.connected("PC"));
    s.vault().revoke_key("PC").unwrap();
    let reply = s.sign_in("PC", &password, None);
    assert_eq!(reply["ok"]["computer"], "PC", "{reply}");
    // The key-add key was k's, and the sign-in is owner's.
    s.write("PC", "P.SLDPRT", "two");
    let reply = s.check_in("PC", "P.SLDPRT", &[], json!({}));
    assert_eq!(reply["ok"]["version"], 2, "{reply}");
}

#[test]
fn a_sign_in_that_fails_half_way_leaves_the_old_one_working() {
    let s = start();
    let password = s.account();
    s.sign_in("NEW", &password, Some("NEW-PC"));
    let before = s.settings_file("NEW");

    // The server makes the key, and its answer is lost.
    s.trouble("/sign-in", true, false);
    assert!(s.sign_in("NEW", &password, None)["error"].is_string());
    assert_eq!(s.settings_file("NEW"), before);
    assert!(s.connected("NEW"));

    // The answer arrives, and can't be saved.
    let in_the_way = s.dir.path().join("NEW.new");
    fs::create_dir(&in_the_way).unwrap();
    refused(&s.sign_in("NEW", &password, None), "saving");
    assert_eq!(s.settings_file("NEW"), before);
    assert!(s.connected("NEW"));

    fs::remove_dir(&in_the_way).unwrap();
    assert!(s.sign_in("NEW", &password, None)["ok"].is_object());
    assert_ne!(s.settings_file("NEW"), before);
    assert!(s.connected("NEW"));
    let keys = s.vault().keys().unwrap();
    assert_eq!(
        keys.iter().filter(|k| k.actor.computer == "NEW-PC").count(),
        1
    );
}

#[test]
fn a_server_from_before_passwords_is_named_as_such() {
    let s = start();
    let listener = s
        ._runtime
        .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
        .unwrap();
    let server = format!("http://{}", listener.local_addr().unwrap());
    // An older server has no such request. This one reads it before saying so, because Windows can
    // report an answer that comes sooner as a lost connection.
    let app = axum::Router::new()
        .fallback(|_: axum::body::Bytes| async { axum::http::StatusCode::NOT_FOUND });
    s._runtime
        .spawn(async move { axum::serve(listener, app).await });
    let request = json!({"server": server, "folder": s.folder("NEW"),
        "username": "owner", "password": a_password()});
    refused(&s.ask("NEW", &["setup"], &request.to_string()), "too old");
}

#[test]
fn a_new_server_gets_a_folder_of_its_own() {
    let s = with_a_part();
    let (other, password) = (start(), a_password());
    other.vault().set_password("owner", &password).unwrap();
    let before = s.settings_file("PC");
    let switch = |folder: &Path, same_vault: bool| {
        let request = json!({"server": other.server, "folder": folder, "username": "owner",
            "password": password, "same_vault": same_vault});
        s.ask("PC", &["setup"], &request.to_string())
    };
    // The folder with the first vault's part, and an empty folder inside it.
    refused(&switch(&s.folder("PC"), false), "empty folder");
    let inside = s.folder("PC").join("new");
    fs::create_dir(&inside).unwrap();
    refused(&switch(&inside, false), "empty folder");
    assert_eq!(s.settings_file("PC"), before);
    assert!(other.vault().keys().unwrap().iter().all(|k| !k.signed_in));

    let fresh = s.dir.path().join("fresh");
    assert!(switch(&fresh, false)["ok"].is_object());
    assert!(s.settings_file("PC").contains("fresh"));
}

#[test]
fn the_same_vault_at_a_new_address_keeps_its_folder() {
    let s = with_a_part();
    let password = s.account();
    // The same server, reached by another name.
    let address = s.server.replace("127.0.0.1", "localhost");
    let request = json!({"server": address, "folder": s.folder("LAPTOP"), "username": "owner",
        "password": password, "computer": "NEW", "same_vault": true});
    fs::create_dir_all(s.folder("LAPTOP")).unwrap();
    fs::write(s.folder("LAPTOP").join("kept.txt"), "kept").unwrap();
    let reply = s.ask("LAPTOP", &["setup"], &request.to_string());
    assert_eq!(reply["ok"]["computer"], "NEW", "{reply}");
}

/// A file elsewhere that only has the same name is not the vault's.
#[test]
fn only_the_vaults_own_copy_is_acted_on() {
    let s = with_a_part();
    s.on("PC", &["check-out"], "P.SLDPRT");
    s.write("PC", "P.SLDPRT", "my work");
    let downloads = s.dir.path().join("downloads");
    fs::create_dir(&downloads).unwrap();
    let other = downloads.join("p.sldprt");
    fs::write(&other, "another part").unwrap();

    let check_in = |file: &Path| {
        let request = json!({"file": file, "comment": "", "card": {}, "references": []});
        s.ask("PC", &["check-in"], &request.to_string())
    };
    let expected = s.folder("PC").join("P.SLDPRT");
    let at = expected.to_str().unwrap();
    let elsewhere = other.to_str().unwrap();
    for refusal in [
        check_in(&other),
        s.ask("PC", &["undo-check-out", elsewhere], ""),
        s.ask("PC", &["check-out", elsewhere], ""),
        s.ask("PC", &["change-state", elsewhere, "retire"], ""),
    ] {
        refused(&refusal, "not the vault's copy");
        refused(&refusal, at);
    }
    assert_eq!(s.holder("P.SLDPRT").as_deref(), Some("PC"));
    assert_eq!(fs::read_to_string(&other).unwrap(), "another part");
    let rows = s.ask("PC", &["overview"], &json!([other, expected]).to_string());
    assert_eq!(rows["ok"][0]["expected"], json!(expected), "{rows}");
    assert_eq!(rows["ok"][1]["expected"], Value::Null, "{rows}");

    // A longer way round is the same file, and on Windows so are other capitals.
    let name = if cfg!(windows) {
        "p.SLDPRT"
    } else {
        "P.SLDPRT"
    };
    let round = s.folder("PC").join("..").join("PC").join(name);
    let reply = check_in(&round);
    assert_eq!(reply["ok"]["version"], 2, "{reply}");
}

#[test]
fn a_file_moved_in_the_vault_says_where_it_belongs_now() {
    let s = with_a_part();
    s.on("PC", &["check-out"], "P.SLDPRT");
    let k = vault::Actor {
        user: "k".into(),
        computer: "PC".into(),
    };
    s.vault().move_to(&k, "P.SLDPRT", "Projects").unwrap();
    s.write("PC", "P.SLDPRT", "my work");
    let there = s.folder("PC").join("Projects").join("P.SLDPRT");
    refused(
        &s.check_in("PC", "P.SLDPRT", &[], json!({})),
        there.to_str().unwrap(),
    );
    fs::create_dir(there.parent().unwrap()).unwrap();
    fs::rename(s.folder("PC").join("P.SLDPRT"), &there).unwrap();
    let reply = s.check_in("PC", "Projects/P.SLDPRT", &[], json!({}));
    assert_eq!(reply["ok"]["version"], 2, "{reply}");
}

/// An assembly that uses a stranger with the name of a vault file. Checking that in can't help.
#[test]
fn an_assembly_that_uses_another_file_of_that_name_is_told_so() {
    let s = with_a_part();
    let downloads = s.dir.path().join("downloads");
    fs::create_dir(&downloads).unwrap();
    let other = downloads.join("P.SLDPRT");
    fs::write(&other, "another part").unwrap();
    s.write("PC", "A.SLDASM", "assembly");
    let request = json!({"file": s.folder("PC").join("A.SLDASM"), "comment": "", "card": {},
        "references": [{"file": other, "quantity": 1}]});
    let reply = s.ask("PC", &["check-in"], &request.to_string());
    refused(&reply, "is not the vault's copy of P.SLDPRT");
    refused(&reply, s.folder("PC").join("P.SLDPRT").to_str().unwrap());

    // The same content is the same part, wherever it lies.
    fs::write(&other, "one").unwrap();
    let reply = s.ask("PC", &["check-in"], &request.to_string());
    assert_eq!(reply["ok"]["version"], 1, "{reply}");
}

/// The add-in stores a new part twice, to get its number into the file.
#[test]
fn a_file_added_from_elsewhere_gets_its_second_version() {
    let s = start();
    let downloads = s.dir.path().join("downloads");
    fs::create_dir_all(&downloads).unwrap();
    fs::create_dir_all(s.folder("PC")).unwrap();
    let file = downloads.join("N.SLDPRT");
    fs::write(&file, "one").unwrap();
    let check_in = |just_added: bool| {
        let request = json!({"file": file, "comment": "", "card": {}, "references": [],
            "just_added": just_added});
        s.ask("PC", &["check-in"], &request.to_string())
    };
    let check_out = ["check-out", file.to_str().unwrap(), "--just-added"];
    assert_eq!(check_in(false)["ok"]["version"], 1);
    refused(&s.ask("PC", &check_out[..2], ""), "not the vault's copy");
    let reply = s.ask("PC", &check_out, "");
    assert!(reply["ok"].is_object(), "{reply}");
    working::set_writable(&file, true).unwrap();
    fs::write(&file, "two").unwrap();
    refused(&check_in(false), "not the vault's copy");
    assert_eq!(check_in(true)["ok"]["version"], 2);
}

impl Setup {
    /// As a server that doesn't check its names could have it.
    fn tamper(&self, name: &str, column: &str, value: &str) {
        let db =
            rusqlite::Connection::open(self.dir.path().join("vault").join("vault.db")).unwrap();
        let sql = format!("UPDATE files SET {column} = ?1 WHERE name = ?2");
        assert_eq!(db.execute(&sql, [value, name]).unwrap(), 1);
    }
}

#[test]
fn names_from_the_server_stay_inside_the_vault_folder() {
    let s = start();
    for name in [
        "good.txt",
        "up.txt",
        "rooted.txt",
        "slash.txt",
        "stream.txt",
        "device.txt",
    ] {
        s.write("PC", name, name);
        let reply = s.check_in("PC", name, &[], json!({}));
        assert_eq!(reply["ok"]["version"], 1, "{reply}");
    }
    let outside = s.dir.path().join("outside");
    fs::create_dir(&outside).unwrap();
    s.tamper("up.txt", "folder", "../outside");
    // Backslashes are not split on, so this whole path would replace the vault folder.
    s.tamper("rooted.txt", "folder", outside.to_str().unwrap());
    s.tamper("slash.txt", "folder", "/rooted");
    s.tamper("stream.txt", "folder", "good.txt:hidden");
    s.tamper("device.txt", "folder", "a/NUL");

    let listed = s.ask("LAPTOP", &["search"], "txt");
    assert_eq!(listed["ok"].as_array().unwrap().len(), 1, "{listed}");
    for name in [
        "up.txt",
        "rooted.txt",
        "slash.txt",
        "stream.txt",
        "device.txt",
    ] {
        refused(&s.ask("LAPTOP", &["open", name], ""), "can't be kept");
    }
    assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
    assert_eq!(
        s.ask("LAPTOP", &["open", "good.txt"], "")["ok"]["fetched"],
        1
    );
}

#[test]
fn a_folder_with_files_is_only_taken_if_they_are_the_vaults() {
    let s = with_a_part();
    let password = s.account();
    let folder = s.dir.path().join("used");
    fs::create_dir_all(folder.join("Mine")).unwrap();
    let connect = |same_vault: bool| {
        let request = json!({"server": s.server, "folder": folder, "username": "owner",
            "password": password, "computer": "NEW", "same_vault": same_vault});
        s.ask("NEW", &["setup"], &request.to_string())
    };
    // The vault's file at its place, with its content, and what SOLIDWORKS leaves about.
    fs::write(folder.join("P.SLDPRT"), "one").unwrap();
    fs::write(folder.join("~$P.SLDPRT"), "lock").unwrap();
    for (file, content) in [
        ("notes.docx", "my own"),
        ("Mine/P.SLDPRT", "one"),
        ("P.SLDPRT", "another part"),
    ] {
        fs::write(folder.join(file), content).unwrap();
        let reply = connect(false);
        refused(&reply, "Pick an empty folder");
        refused(
            &reply,
            Path::new(file).file_name().unwrap().to_str().unwrap(),
        );
        assert!(!s.dir.path().join("NEW.json").exists());
        if file == "P.SLDPRT" {
            fs::write(folder.join(file), "one").unwrap();
        } else {
            fs::remove_file(folder.join(file)).unwrap();
        }
    }
    // No key is left behind by the refusals.
    assert!(
        s.vault()
            .keys()
            .unwrap()
            .iter()
            .all(|k| k.actor.computer != "NEW")
    );
    assert!(connect(false)["ok"].is_object());

    // Connecting again with a key goes by the same rule, and can be told otherwise.
    fs::remove_file(s.dir.path().join("NEW.json")).unwrap();
    fs::write(folder.join("notes.docx"), "my own").unwrap();
    refused(&connect(false), "notes.docx");
    assert!(connect(true)["ok"].is_object());
}

#[test]
fn the_server_and_folder_can_be_saved_before_signing_in() {
    let s = start();
    let folder = s.dir.path().join("later");
    let request = json!({"server": s.server, "folder": folder, "later": true});
    let reply = s.ask("LATER", &["setup"], &request.to_string());
    assert_eq!(reply["ok"], json!({"signed_out": true}), "{reply}");
    assert!(folder.is_dir() && !s.connected("LATER"));
    let password = s.account();
    let request = json!({"username": "owner", "password": password, "keep": true});
    let reply = s.ask("LATER", &["sign-in"], &request.to_string());
    assert_eq!(reply["ok"]["signed_in"], true, "{reply}");
    assert!(s.connected("LATER"));

    // A new server signs out, and doesn't take over a folder with files in it.
    let request = json!({"server": "http://127.0.0.1:1", "folder": folder, "later": true});
    fs::write(folder.join("Mine.SLDPRT"), "mine").unwrap();
    refused(
        &s.ask("LATER", &["setup"], &request.to_string()),
        "new, empty folder",
    );
    assert!(s.connected("LATER"));
}

#[test]
fn a_file_is_checked_approved_and_released_through_the_workflows_own_steps() {
    let s = with_a_part();
    let path = s.folder("PC").join("P.SLDPRT");
    let row = || {
        let input = json!([path]).to_string();
        s.ask("PC", &["overview"], &input)["ok"][0].clone()
    };
    let step = |name: &str| {
        let row = row();
        let ways = row["transitions"].as_array().unwrap();
        ways.iter()
            .find(|way| way["name"] == name)
            .unwrap_or_else(|| panic!("{name}: {ways:?}"))
            .clone()
    };
    let go = |way: &Value, values: Value| {
        let request = json!({"transition": way["id"], "files": [path], "values": values,
            "latest": true});
        s.ask("PC", &["transition"], &request.to_string())
    };

    let check = step("Check");
    // What is asked comes with the step, and a value left out is refused.
    assert_eq!(check["asks"][0]["variable"], "Checked By", "{check}");
    assert!(go(&check, json!({}))["error"].is_string());
    let today = "2026-01-02";
    let reply = go(&check, json!({"Checked By": "ab", "Checked Date": today}));
    assert_eq!(reply["ok"][0]["state_name"], "Checked", "{reply}");

    // What is on the screen must be what gets approved.
    working::set_writable(&path, true).unwrap();
    fs::write(&path, "other").unwrap();
    let approve = step("Approve");
    let values = json!({"Approved By": "cd", "Approved Date": today});
    refused(&go(&approve, values.clone()), "not the latest version");
    fs::write(&path, "one").unwrap();
    assert!(go(&approve, values)["ok"].is_array());

    let reply = go(&step("Release"), json!({}));
    assert_eq!(reply["ok"][0]["state"], "released", "{reply}");
}

#[test]
fn what_is_written_at_release_becomes_the_released_version() {
    let s = with_a_part();
    let path = s.folder("PC").join("P.SLDPRT");
    let step = |name: &str| {
        let input = json!([path]).to_string();
        let row = s.ask("PC", &["overview"], &input)["ok"][0].clone();
        let ways = row["transitions"].as_array().unwrap().clone();
        ways.into_iter().find(|way| way["name"] == name).unwrap()["id"].clone()
    };
    for (name, by) in [("Check", "Checked"), ("Approve", "Approved")] {
        let values = json!({format!("{by} By"): "ab", format!("{by} Date"): "2026-01-02"});
        let request = json!({"transition": step(name), "files": [path], "values": values});
        let reply = s.ask("PC", &["transition"], &request.to_string());
        assert!(reply["ok"].is_array(), "{reply}");
    }

    let request = json!({"files": [path]});
    let prepared = s.ask("PC", &["prepare-release"], &request.to_string())["ok"].clone();
    let file = &prepared["files"][0];
    assert_eq!(file["fields"]["Checked By"], "AB", "{prepared}");
    let copy = PathBuf::from(file["copy"].as_str().unwrap());
    fs::write(&copy, "one, approved").unwrap();
    let release = |written: &str| {
        let request = json!({"transition": step("Release"), "files": [path],
            "updates": [{"name": "P.SLDPRT", "version": file["version"], "copy": copy,
                "written": {"Checked By": written}}]});
        s.ask("PC", &["release-with-content"], &request.to_string())
    };
    // Initials that aren't what the vault records are refused, and nothing changes.
    assert!(release("ZZ")["error"].is_string());
    assert_eq!(s.read("PC", "P.SLDPRT"), "one");
    let reply = release("AB");
    assert_eq!(reply["ok"], json!({"problems": []}), "{reply}");
    assert_eq!(s.read("PC", "P.SLDPRT"), "one, approved");
    assert!(read_only(&path));
    let status = s.on("PC", &["status"], "P.SLDPRT");
    assert_eq!(status["ok"]["file"]["state"], "released", "{status}");
    assert_eq!(status["ok"]["local_version"], 2, "{status}");
    fs::remove_dir_all(prepared["staging"].as_str().unwrap()).unwrap();
}

#[test]
fn a_job_from_a_release_is_taken_done_and_its_export_fetched() {
    let s = with_a_part();
    let path = s.folder("PC").join("P.SLDPRT");
    assert_eq!(s.ask("PC", &["jobs"], "")["ok"], json!([]));
    // An administrator's doing, which this computer's key is not allowed.
    let admin = Actor {
        user: "k".into(),
        computer: "PC".into(),
    };
    let mut workflow = json!(s.vault().workflow().unwrap());
    for way in workflow["transitions"].as_array_mut().unwrap() {
        if way["name"] == "Release" {
            way["actions"] = json!([{"name": "STEP", "kind": "step"}]);
        }
    }
    let workflow = serde_json::from_value(workflow).unwrap();
    s.vault().set_workflow(&admin, &workflow).unwrap();
    for (name, by) in [
        ("Check", "Checked"),
        ("Approve", "Approved"),
        ("Release", ""),
    ] {
        let input = json!([path]).to_string();
        let row = s.ask("PC", &["overview"], &input)["ok"][0].clone();
        let ways = row["transitions"].as_array().unwrap().clone();
        let id = ways.into_iter().find(|way| way["name"] == name).unwrap()["id"].clone();
        let values = if by.is_empty() {
            json!({})
        } else {
            json!({format!("{by} By"): "ab", format!("{by} Date"): "2026-01-02"})
        };
        let request = json!({"transition": id, "files": [path], "values": values});
        let reply = s.ask("PC", &["transition"], &request.to_string());
        assert!(reply["ok"].is_array(), "{reply}");
    }

    let waiting = s.ask("PC", &["jobs"], "")["ok"].clone();
    assert_eq!(waiting[0]["names"], json!(["P.SLDPRT"]), "{waiting}");
    let id = waiting[0]["id"].clone();
    let taken = s.ask("PC", &["take-job"], &json!({"id": id}).to_string())["ok"].clone();
    let file = PathBuf::from(taken["file"].as_str().unwrap());
    assert_eq!(fs::read_to_string(&file).unwrap(), "one", "{taken}");
    assert!(read_only(&file));
    let kept = s.ask("PC", &["renew-job"], &json!({"id": id}).to_string());
    assert_eq!(kept["ok"]["state"], "running", "{kept}");
    // Given back, it was no attempt and can be taken again.
    let back = s.ask("PC", &["give-back-job"], &json!({"id": id}).to_string());
    assert_eq!(
        back["ok"],
        json!({"given_back": true, "not_held": false}),
        "{back}"
    );
    let jobs = s.vault().export_jobs(None).unwrap();
    assert_eq!(
        (jobs[0].state, jobs[0].attempts),
        (vault::JobState::Waiting, 0)
    );
    let back = s.ask("PC", &["give-back-job"], &json!({"id": id}).to_string());
    assert_eq!(
        back["ok"],
        json!({"given_back": false, "not_held": true}),
        "{back}"
    );
    s.ask("PC", &["take-job"], &json!({"id": id}).to_string());
    // An older server has no such request, and the job stays taken.
    s.trouble.lock().unwrap().keeps_jobs = true;
    let back = s.ask("PC", &["give-back-job"], &json!({"id": id}).to_string());
    assert_eq!(
        back["ok"],
        json!({"given_back": false, "not_held": false}),
        "{back}"
    );
    assert_eq!(
        s.vault().export_jobs(None).unwrap()[0].state,
        vault::JobState::Running
    );
    let folder = PathBuf::from(taken["folder"].as_str().unwrap());
    let made = folder.join("out.step");
    fs::write(&made, "solid").unwrap();
    let request = json!({"id": id, "name": "P_R0.step", "path": made});
    let done = s.ask("PC", &["finish-job"], &request.to_string());
    assert_eq!(done["ok"]["name"], "P_R0.step", "{done}");
    assert_eq!(s.ask("PC", &["jobs"], "")["ok"], json!([]));

    // A job that stopped SOLIDWORKS is ended for good, whether it was still taken or back to
    // waiting. One that is done is left as it is.
    let stop = json!({"id": id, "message": "SOLIDWORKS stopped during this export."}).to_string();
    let reply = s.ask("PC", &["stop-job"], &stop);
    assert_eq!(reply["ok"], json!({"stopped": false}), "{reply}");
    let number = id.as_i64().unwrap();
    for taken_first in [true, false] {
        let admin_again = s.vault().redo_job(number).unwrap();
        assert_eq!(admin_again.state, vault::JobState::Waiting);
        if taken_first {
            s.ask("PC", &["take-job"], &json!({"id": id}).to_string());
        }
        let reply = s.ask("PC", &["stop-job"], &stop);
        assert_eq!(reply["ok"], json!({"stopped": true}), "{reply}");
        assert_eq!(s.ask("PC", &["jobs"], "")["ok"], json!([]));
        let jobs = s.vault().export_jobs(None).unwrap();
        assert_eq!(jobs[0].state, vault::JobState::Failed);
        assert_eq!(jobs[0].message, "SOLIDWORKS stopped during this export.");
    }

    let exports = s.ask("PC", &["exports", "P.SLDPRT"], "")["ok"].clone();
    let request = json!({"file": "P.SLDPRT", "id": exports[0]["id"]});
    let saved = s.ask("PC", &["save-export"], &request.to_string())["ok"]["path"].clone();
    let saved = PathBuf::from(saved.as_str().unwrap());
    assert_eq!(fs::read_to_string(&saved).unwrap(), "solid");
    fs::remove_dir_all(saved.parent().unwrap()).unwrap();
    for file in [file, made] {
        let _ = working::set_writable(&file, true);
    }
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn the_add_in_is_told_whether_the_server_has_a_workflow() {
    let s = with_a_part();
    let path = s.folder("PC").join("P.SLDPRT");
    let row = || s.ask("PC", &["overview"], &json!([path]).to_string())["ok"][0].clone();
    assert_eq!(row()["workflow"], true, "{}", row());
    assert!(row()["transitions"].is_array(), "{}", row());
    // No ways onward while checked out, which is not the same as a server without any.
    s.ask("PC", &["check-out", path.to_str().unwrap()], "");
    assert_eq!(row()["workflow"], true, "{}", row());
    assert!(row()["transitions"].is_null(), "{}", row());
    s.ask("PC", &["undo-check-out", path.to_str().unwrap()], "");

    s.trouble.lock().unwrap().older = true;
    let old = row();
    assert_eq!(old["workflow"], false, "{old}");
    assert!(old["transitions"].is_null(), "{old}");
    assert_eq!(old["in_vault"], true, "{old}");
}

#[test]
fn a_check_in_can_replace_the_latest_version() {
    let s = with_a_part();
    let free = json!({"version": 1, "reason": null});
    assert_eq!(s.overwritable("PC", "P.SLDPRT"), free);
    let new = json!({"version": null, "reason": null});
    assert_eq!(s.overwritable("PC", "New.SLDPRT"), new);
    s.ask("LAPTOP", &["open", "P.SLDPRT"], "");
    let old = s.read("LAPTOP", "P.SLDPRT");

    refused(
        &s.overwrite("PC", "P.SLDPRT", 1, json!({})),
        "not checked out",
    );
    s.on("PC", &["check-out"], "P.SLDPRT");
    s.write("PC", "P.SLDPRT", "better");
    refused(
        &s.overwrite("PC", "P.SLDPRT", 2, json!({})),
        "the latest is 1",
    );
    refused(
        &s.overwrite("PC", "P.SLDPRT", 1, json!({"version": null})),
        "which version",
    );
    refused(&s.overwrite("PC", "New.SLDPRT", 1, json!({})), "");
    // The other way to ask never takes such a request for one that adds a version.
    let request = json!({"file": s.folder("PC").join("P.SLDPRT"), "comment": "", "card": {},
        "references": [], "version": 1});
    refused(
        &s.ask("PC", &["check-in"], &request.to_string()),
        "adds a version",
    );
    assert_eq!(s.vault().history("P.SLDPRT").unwrap().len(), 1);

    let done = s.overwrite("PC", "P.SLDPRT", 1, json!({"card": {"Material": "S355"}}));
    assert_eq!(done["ok"]["version"], 1, "{done}");
    assert_eq!(done["ok"]["part_number"], "P-00001", "{done}");
    assert!(read_only(&s.folder("PC").join("P.SLDPRT")));
    assert_eq!(s.vault().history("P.SLDPRT").unwrap().len(), 1);
    let row = s.row("PC", "P.SLDPRT");
    assert_eq!(
        (&row["local_version"], &row["replaced"]),
        (&json!(1), &json!(false))
    );

    // The laptop has what was replaced: an old copy, not the latest and not somebody's work.
    for row in [
        s.row("LAPTOP", "P.SLDPRT"),
        s.on("LAPTOP", &["status"], "P.SLDPRT")["ok"].clone(),
    ] {
        assert_eq!(
            (&row["local_version"], &row["replaced"]),
            (&json!(1), &json!(true)),
            "{row}"
        );
    }
    refused(
        &s.on("LAPTOP", &["change-state", "release"], "P.SLDPRT"),
        "not the latest",
    );
    s.write("LAPTOP", "A.SLDASM", "asm");
    refused(
        &s.check_in("LAPTOP", "A.SLDASM", &["P.SLDPRT"], json!({})),
        "is an old copy: version 1 was replaced",
    );
    // Nothing replaces it by itself, and asking for the latest does.
    assert_eq!(s.read("LAPTOP", "P.SLDPRT"), old);
    s.ask("LAPTOP", &["open", "P.SLDPRT"], "");
    assert_eq!(s.read("LAPTOP", "P.SLDPRT"), "better");
    let added = s.check_in("LAPTOP", "A.SLDASM", &["P.SLDPRT"], json!({}));
    assert_eq!(added["ok"]["version"], 1, "{added}");

    // Now it is used.
    let reason = s.overwritable("PC", "P.SLDPRT")["reason"].to_string();
    assert!(reason.contains("A.SLDASM"), "{reason}");
    s.on("PC", &["check-out"], "P.SLDPRT");
    s.write("PC", "P.SLDPRT", "best");
    refused(&s.overwrite("PC", "P.SLDPRT", 1, json!({})), "uses it");
    assert_eq!(s.read("PC", "P.SLDPRT"), "best");
    assert!(!read_only(&s.folder("PC").join("P.SLDPRT")));
    let next = s.check_in("PC", "P.SLDPRT", &[], json!({}));
    assert_eq!(next["ok"]["version"], 2);
}

#[test]
fn work_on_a_copy_of_replaced_content_is_kept() {
    let s = with_a_part();
    s.ask("LAPTOP", &["open", "P.SLDPRT"], "");
    let copy = s.folder("LAPTOP").join("P.SLDPRT");
    working::set_writable(&copy, true).unwrap();
    s.write("LAPTOP", "P.SLDPRT", "changed without a check-out");
    s.on("PC", &["check-out"], "P.SLDPRT");
    s.write("PC", "P.SLDPRT", "better");
    s.overwrite("PC", "P.SLDPRT", 1, json!({}));
    let row = s.row("LAPTOP", "P.SLDPRT");
    assert_eq!(
        (&row["local_version"], &row["replaced"]),
        (&Value::Null, &json!(false))
    );
    refused(
        &s.ask("LAPTOP", &["open", "P.SLDPRT"], ""),
        "changes that are not",
    );
    refused(
        &s.on("LAPTOP", &["check-out"], "P.SLDPRT"),
        "changes that are not",
    );
    assert_eq!(s.read("LAPTOP", "P.SLDPRT"), "changed without a check-out");
}

#[test]
fn an_older_server_is_named_and_nothing_is_added() {
    let s = with_a_part();
    s.trouble.lock().unwrap().adds_only = true;
    let reason = s.overwritable("PC", "P.SLDPRT")["reason"].to_string();
    assert!(reason.contains("too old to replace"), "{reason}");
    s.on("PC", &["check-out"], "P.SLDPRT");
    s.write("PC", "P.SLDPRT", "better");
    refused(
        &s.overwrite("PC", "P.SLDPRT", 1, json!({})),
        "too old to replace",
    );
    let history = s.vault().history("P.SLDPRT").unwrap();
    assert_eq!((history.len(), history[0].overwritten.len()), (1, 0));
    assert!(s.vault().file("P.SLDPRT").unwrap().checkout.is_some());
}

#[test]
fn signing_out_tries_a_server_that_does_not_answer_once() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let dir = TempDir::new().unwrap();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let server = format!("http://{}", listener.local_addr().unwrap());
    let tries = Arc::new(AtomicUsize::new(0));
    let count = tries.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            count.fetch_add(1, Ordering::SeqCst);
            // Read, so that it is an end without an answer and not a refusal.
            let _ = std::io::Read::read(&mut stream.unwrap(), &mut [0; 4096]);
        }
    });
    let settings = dir.path().join("PC.json");
    let content = json!({"server": server, "key": "key", "folder": dir.path().join("folder")});
    fs::write(&settings, content.to_string()).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_pdm-helper"))
        .env("PDM_HELPER_SETTINGS", &settings)
        .arg("sign-out")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let input = child
        .stdin
        .take()
        .unwrap()
        .write_all(br#"{"confirmed":true}"#);
    input.unwrap();
    let output = child.wait_with_output().unwrap();
    let answer: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(answer["ok"]["signed_out"], true, "{answer}");
    assert_eq!(answer["ok"]["server_told"], false, "{answer}");
    assert_eq!(tries.load(Ordering::SeqCst), 1);
}

/// Replaces the latest version from another computer, which keeps its number.
fn replace_latest(s: &Setup, name: &str, content: &str, uses: &[&str]) {
    let file = s.vault().file(name).unwrap();
    let details = vault::CheckIn {
        references: Some(
            uses.iter()
                .map(|used| vault::Reference {
                    name: (*used).into(),
                    version: None,
                    quantity: 1,
                    configuration: None,
                })
                .collect(),
        ),
        ..Default::default()
    };
    let laptop = Actor {
        computer: "LAPTOP".into(),
        ..pc()
    };
    s.vault().check_out(&laptop, name).unwrap();
    s.vault()
        .overwrite(
            &laptop,
            name,
            file.latest_version,
            content.as_bytes(),
            &details,
        )
        .unwrap();
}

fn stored(s: &Setup, name: &str) -> String {
    let latest = s.vault().history(name).unwrap().remove(0);
    let mut content = Vec::new();
    s.vault().read(&latest, &mut content).unwrap();
    String::from_utf8(content).unwrap()
}

#[test]
fn a_rename_does_not_undo_a_version_that_was_replaced_meanwhile() {
    let s = start();
    s.write("PC", "Old.SLDPRT", "part");
    s.write("PC", "A.SLDASM", "asm");
    s.check_in("PC", "Old.SLDPRT", &[], json!({}));
    s.check_in("PC", "A.SLDASM", &["Old.SLDPRT"], json!({}));
    let moves = json!([{"name": "Old.SLDPRT", "new_name": "New.SLDPRT", "folder": ""}]);
    let rename = |meanwhile: &dyn Fn()| {
        let request = json!({ "moves": moves }).to_string();
        let prepared = s.ask("PC", &["prepare-relocation"], &request)["ok"].clone();
        let user = &prepared["users"][0];
        let copy = user["copy"].as_str().unwrap();
        let content = fs::read_to_string(copy).unwrap();
        fs::write(copy, format!("{content}, with New")).unwrap();
        meanwhile();
        // As the add-in sends it, without a word about what the copy was made from.
        let users = json!([{"name": user["name"], "version": user["version"], "copy": copy}]);
        let request = json!({"moves": moves, "users": users}).to_string();
        let answer = s.ask("PC", &["relocate"], &request);
        fs::remove_dir_all(prepared["staging"].as_str().unwrap()).unwrap();
        answer
    };
    let better = || replace_latest(&s, "A.SLDASM", "better asm", &["Old.SLDPRT"]);
    refused(&rename(&better), "meanwhile");
    assert_eq!(stored(&s, "A.SLDASM"), "better asm");
    let again = rename(&|| ());
    assert!(again["ok"].is_object(), "{again}");
    assert_eq!(stored(&s, "A.SLDASM"), "better asm, with New");
}

#[test]
fn a_release_does_not_undo_a_version_that_was_replaced_meanwhile() {
    let s = with_a_part();
    let path = s.folder("PC").join("P.SLDPRT");
    // Finishing a minor edit brings content too, and its version can still be replaced.
    check_and_approve(&s.vault(), &pc(), "P.SLDPRT");
    for step in [Action::Release, Action::MinorEdit] {
        s.vault().change_state(&pc(), "P.SLDPRT", step).unwrap();
    }
    s.on("PC", &["check-out"], "P.SLDPRT");
    s.write("PC", "P.SLDPRT", "fix");
    s.check_in("PC", "P.SLDPRT", &[], json!({}));
    let workflow = s.vault().workflow().unwrap();
    let mut steps = workflow.transitions.iter();
    let finish = steps.find(|step| step.key == "finish-minor-edit").unwrap();
    let release = |meanwhile: &dyn Fn()| {
        let request = json!({"files": [path]}).to_string();
        let prepared = s.ask("PC", &["prepare-release"], &request)["ok"].clone();
        let file = &prepared["files"][0];
        let copy = file["copy"].as_str().unwrap();
        let content = fs::read_to_string(copy).unwrap();
        fs::write(copy, format!("{content}, signed")).unwrap();
        meanwhile();
        let request = json!({"transition": finish.id, "files": [path],
            "values": {"Checked By": "ab", "Checked Date": "2026-01-02"},
            "updates": [{"name": "P.SLDPRT", "version": file["version"], "copy": copy}]});
        let answer = s.ask("PC", &["release-with-content"], &request.to_string());
        fs::remove_dir_all(prepared["staging"].as_str().unwrap()).unwrap();
        answer
    };
    let better = || replace_latest(&s, "P.SLDPRT", "better fix", &[]);
    refused(&release(&better), "meanwhile");
    assert_eq!(stored(&s, "P.SLDPRT"), "better fix");
    s.ask("PC", &["open", "P.SLDPRT"], "");
    let again = release(&|| ());
    assert_eq!(again["ok"], json!({"problems": []}), "{again}");
    assert_eq!(stored(&s, "P.SLDPRT"), "better fix, signed");
}

//! Actions on transitions: the jobs they leave, who does them, and what is kept.

use std::sync::{Arc, Barrier};

use serde_json::{Value, json};
use tempfile::TempDir;
use vault::{
    Actor, CheckIn, Checksum, Error, Job, JobState, KeyInfo, NewUser, Said, Vault, Which,
    WorkflowInput,
};

/// Made as the test runs, so that no password is ever written down.
fn a_password() -> String {
    uuid::Uuid::new_v4().to_string()
}

fn pc() -> Actor {
    Actor {
        user: "k".into(),
        computer: "PC".into(),
    }
}

fn signed_in(v: &Vault, name: &str) -> KeyInfo {
    let password = a_password();
    let user = NewUser {
        username: name.into(),
        full_name: String::new(),
        password: password.clone(),
        groups: vec![1],
        initials: String::new(),
    };
    v.add_user(&pc(), &user).unwrap();
    let key = v.sign_in(name, &password, name, true).unwrap().key;
    v.authenticate(&key).unwrap().unwrap()
}

fn vault() -> (TempDir, Vault) {
    let dir = TempDir::new().unwrap();
    let v = Vault::create(&dir.path().join("vault")).unwrap();
    (dir, v)
}

/// Changes the actions of one transition.
fn set_actions(v: &Vault, key: &str, actions: Value) -> vault::Result<vault::Workflow> {
    let mut workflow = serde_json::to_value(v.workflow().unwrap()).unwrap();
    let transitions = workflow["transitions"].as_array_mut().unwrap();
    for transition in transitions.iter_mut() {
        // Left out, they stay as they are.
        if transition["key"] == key {
            transition["actions"] = actions.clone();
        } else {
            transition.as_object_mut().unwrap().remove("actions");
        }
    }
    let input: WorkflowInput = serde_json::from_value(workflow).unwrap();
    v.set_workflow(&pc(), &input)
}

fn go(v: &Vault, name: &str, key: &'static str, step: &str) {
    let values = [
        (format!("{step} By"), "ab".to_owned()),
        (format!("{step} Date"), "2026-01-02".to_owned()),
    ];
    let said = Said {
        comment: None,
        values: if step.is_empty() {
            Default::default()
        } else {
            values.into()
        },
    };
    v.transition(&pc(), name, Which::Key(key), &said).unwrap();
}

fn release(v: &Vault, name: &str) {
    go(v, name, "check", "Checked");
    go(v, name, "approve", "Approved");
    go(v, name, "release", "");
}

fn add(v: &Vault, name: &str) {
    v.add(&pc(), name, name.as_bytes(), &CheckIn::default())
        .unwrap();
}

fn sum(content: &[u8]) -> Checksum {
    Checksum::of(content).unwrap().0
}

fn finish(v: &Vault, key: &KeyInfo, id: i64, content: &[u8]) -> vault::Result<vault::Export> {
    v.finish_job(key, id, "P_R0.step", &sum(content), content)
}

/// A vault with a STEP file saved at release, and a released part with its job.
fn with_a_job() -> (TempDir, Vault, i64) {
    let (dir, v) = vault();
    set_actions(&v, "release", json!([{"name": "STEP", "kind": "step"}])).unwrap();
    add(&v, "P.SLDPRT");
    release(&v, "P.SLDPRT");
    let job = v.export_jobs(None).unwrap()[0].id;
    (dir, v, job)
}

fn one(v: &Vault) -> Job {
    v.export_jobs(None).unwrap().remove(0)
}

/// Makes the lease of the job that is running a thing of the past.
fn run_out(dir: &TempDir) {
    let db = rusqlite::Connection::open(dir.path().join("vault/vault.db")).unwrap();
    db.execute(
        "UPDATE jobs SET lease_until = '2000-01-01T00:00:00.000Z' WHERE state = 'running'",
        [],
    )
    .unwrap();
}

#[test]
fn jobs_come_with_the_change_of_state_and_only_with_it() {
    let (_dir, v) = vault();
    set_actions(
        &v,
        "release",
        json!([
            {"name": "PDF", "kind": "pdf", "order": 2},
            {"name": "STL", "kind": "stl", "order": 1},
            {"name": "Off", "kind": "step", "enabled": false},
        ]),
    )
    .unwrap();
    add(&v, "P.SLDPRT");
    add(&v, "A.SLDASM");
    let uses =
        serde_json::from_value(json!([{"name": "P.SLDPRT", "version": null, "quantity": 1}]));
    v.add(
        &pc(),
        "D.SLDDRW",
        &b"d"[..],
        &CheckIn {
            references: Some(uses.unwrap()),
            ..Default::default()
        },
    )
    .unwrap();
    go(&v, "D.SLDDRW", "check", "Checked");
    go(&v, "D.SLDDRW", "approve", "Approved");
    // The part isn't released, so the drawing isn't, and nothing is left to do.
    let said = Said::default();
    let refused = v.transition(&pc(), "D.SLDDRW", Which::Key("release"), &said);
    assert!(matches!(refused, Err(Error::NotReady { .. })));
    assert!(v.export_jobs(None).unwrap().is_empty());

    release(&v, "P.SLDPRT");
    go(&v, "D.SLDDRW", "release", "");
    let jobs: Vec<_> = v
        .export_jobs(Some(JobState::Waiting))
        .unwrap()
        .into_iter()
        .map(|job| (job.file, job.action.name, job.version, job.revision, job.by))
        .collect();
    let job = |file: &str, action: &str| (file.into(), action.into(), 1, Some(0), "k".into());
    assert_eq!(jobs, [job("P.SLDPRT", "STL"), job("D.SLDDRW", "PDF")]);
}

#[test]
fn only_one_of_two_computers_gets_a_job() {
    let (dir, v, id) = with_a_job();
    let keys = [signed_in(&v, "anna"), signed_in(&v, "bo")];
    let start = Arc::new(Barrier::new(2));
    let takers = keys.map(|key| {
        let (root, start) = (dir.path().join("vault"), start.clone());
        std::thread::spawn(move || {
            let v = Vault::open(&root).unwrap();
            start.wait();
            v.take_job(&key, id).is_ok()
        })
    });
    let taken = takers.map(|taker| taker.join().unwrap());
    assert_eq!(taken.iter().filter(|taken| **taken).count(), 1);
    assert_eq!((one(&v).state, one(&v).attempts), (JobState::Running, 1));
}

#[test]
fn a_lease_that_runs_out_frees_the_job() {
    let (dir, v, id) = with_a_job();
    let (anna, bo) = (signed_in(&v, "anna"), signed_in(&v, "bo"));
    assert!(v.take_job(&anna, id).unwrap().lease_until.is_some());
    assert!(matches!(finish(&v, &bo, id, b"x"), Err(Error::Conflict(_))));
    run_out(&dir);
    assert_eq!(one(&v).state, JobState::Waiting);
    assert!(one(&v).message.contains("did not answer"));
    v.take_job(&bo, id).unwrap();
    // What the first computer sends now comes too late.
    let late = finish(&v, &anna, id, b"late");
    assert!(matches!(late, Err(Error::Conflict(_))));
    assert!(v.fail_job(&anna, id, "x").is_err());
    assert!(v.exports("P.SLDPRT").unwrap().is_empty());
    finish(&v, &bo, id, b"step").unwrap();
    assert_eq!(one(&v).state, JobState::Done);
}

#[test]
fn whoever_holds_a_job_can_keep_it_longer() {
    let (dir, v, id) = with_a_job();
    let (anna, bo) = (signed_in(&v, "anna"), signed_in(&v, "bo"));
    assert!(v.renew_job(&anna, id).is_err(), "nobody has it yet");
    v.take_job(&anna, id).unwrap();
    let db = rusqlite::Connection::open(dir.path().join("vault/vault.db")).unwrap();
    // Nearly run out, and then renewed for the full time again.
    db.execute(
        "UPDATE jobs SET lease_until = strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '+5 seconds')",
        [],
    )
    .unwrap();
    let before = one(&v).lease_until;
    assert!(matches!(v.renew_job(&bo, id), Err(Error::Conflict(_))));
    assert_eq!(one(&v).lease_until, before);
    let renewed = v.renew_job(&anna, id).unwrap();
    assert!(renewed.lease_until > before);
    assert_eq!((renewed.state, renewed.attempts), (JobState::Running, 1));
    // The same person on another computer isn't the holder.
    let mut elsewhere = anna.clone();
    elsewhere.actor.computer = "LAPTOP".into();
    assert!(v.renew_job(&elsewhere, id).is_err());
    // Once ended it stays ended.
    run_out(&dir);
    assert!(matches!(v.renew_job(&anna, id), Err(Error::Conflict(_))));
    assert_eq!(one(&v).state, JobState::Waiting);
}

#[test]
fn a_job_given_back_is_waiting_again_and_was_no_attempt() {
    let (dir, v, id) = with_a_job();
    let (anna, bo) = (signed_in(&v, "anna"), signed_in(&v, "bo"));
    let refused = |key: &KeyInfo| matches!(v.give_back_job(key, id), Err(Error::Conflict(_)));
    assert!(refused(&anna), "nobody has it yet");
    // Taken and given back more often than it may be tried.
    for _ in 0..5 {
        v.take_job(&anna, id).unwrap();
        let job = v.give_back_job(&anna, id).unwrap();
        assert_eq!((job.state, job.attempts), (JobState::Waiting, 0));
        assert!(job.computer.is_none() && job.lease_until.is_none());
    }
    let log = v.log(0).unwrap();
    let said: Vec<_> = log.iter().filter(|e| e.action == "give_back_job").collect();
    assert_eq!(said.len(), 5);
    assert_eq!(
        (said[0].user.as_str(), said[0].file_name.as_str()),
        ("anna", "P.SLDPRT")
    );
    assert_eq!(said[0].version, Some(1));

    // An attempt that failed stays counted.
    v.take_job(&anna, id).unwrap();
    v.fail_job(&anna, id, "no licence").unwrap();
    v.take_job(&anna, id).unwrap();
    assert!(refused(&bo));
    let mut elsewhere = anna.clone();
    elsewhere.actor.computer = "LAPTOP".into();
    assert!(refused(&elsewhere));
    assert_eq!(v.give_back_job(&anna, id).unwrap().attempts, 1);

    // Too late once the lease has ended, and that attempt counts.
    v.take_job(&anna, id).unwrap();
    run_out(&dir);
    assert!(refused(&anna));
    assert_eq!((one(&v).state, one(&v).attempts), (JobState::Waiting, 2));
}

#[test]
fn a_job_is_tried_three_times() {
    let (dir, v, id) = with_a_job();
    let anna = signed_in(&v, "anna");
    for attempt in 1..=2 {
        v.take_job(&anna, id).unwrap();
        let job = v.fail_job(&anna, id, "no licence").unwrap();
        assert_eq!((job.state, job.attempts), (JobState::Waiting, attempt));
    }
    v.take_job(&anna, id).unwrap();
    run_out(&dir);
    assert_eq!(one(&v).state, JobState::Failed);
    assert!(v.take_job(&anna, id).is_err());
    assert_eq!(v.redo_job(id).unwrap().attempts, 0);
    v.take_job(&anna, id).unwrap();
    let skipped = v.skip_job(&anna, id, "not sheet metal").unwrap();
    assert_eq!(skipped.state, JobState::Skipped);
}

#[test]
fn what_is_made_is_kept_and_backed_up() {
    let (dir, v, id) = with_a_job();
    let anna = signed_in(&v, "anna");
    v.take_job(&anna, id).unwrap();
    let wrong = v.finish_job(&anna, id, "P.step", &sum(b"other"), &b"one"[..]);
    assert!(matches!(wrong, Err(Error::ChecksumMismatch { .. })));
    let bad = v.finish_job(&anna, id, r"..\P.step", &sum(b"one"), &b"one"[..]);
    assert!(bad.is_err());
    let first = finish(&v, &anna, id, b"first export").unwrap();
    v.redo_job(id).unwrap();
    v.take_job(&anna, id).unwrap();
    finish(&v, &anna, id, b"second export").unwrap();
    let exports = v.exports("P.SLDPRT").unwrap();
    assert_eq!(exports.len(), 2);
    assert_eq!(exports[1], first);
    assert_eq!((first.version, first.revision, first.job), (1, Some(0), id));
    let db = rusqlite::Connection::open(dir.path().join("vault/vault.db")).unwrap();
    assert!(db.execute("DELETE FROM exports", []).is_err());

    let backup = dir.path().join("backup");
    assert!(v.back_up(&backup).unwrap().problems.is_empty());
    let restored = dir.path().join("restored");
    Vault::restore(&backup, &restored).unwrap();
    let restored = Vault::open(&restored).unwrap();
    let mut content = Vec::new();
    restored.read_stored(&first.checksum, &mut content).unwrap();
    assert_eq!(content, b"first export");

    let name = first.checksum.to_string();
    let object = dir.path().join("vault/objects").join(&name[..2]).join(name);
    std::fs::remove_file(object).unwrap();
    assert_eq!(v.verify().unwrap().problems.len(), 1);
    let again = v.back_up(&dir.path().join("again")).unwrap();
    assert_eq!(again.problems.len(), 1);
}

#[test]
fn a_macro_is_an_exact_released_file_of_the_vault() {
    let (_dir, v) = vault();
    add(&v, "Save.swp");
    let action = |checksum: Checksum| {
        json!([{"name": "Mine", "kind": "macro", "options":
            {"file": "Save.swp", "version": 1, "checksum": checksum.to_string()}}])
    };
    let good = action(sum(b"Save.swp"));
    let refused = set_actions(&v, "release", good.clone()).unwrap_err();
    assert!(
        refused.to_string().contains("has to be released"),
        "{refused}"
    );
    release(&v, "Save.swp");
    let refused = set_actions(&v, "release", action(sum(b"else"))).unwrap_err();
    assert!(refused.to_string().contains("checksum"), "{refused}");
    let workflow = set_actions(&v, "release", good).unwrap();
    let release_step = workflow.transitions.iter().find(|t| t.key == "release");
    let kept = release_step.unwrap().actions.clone();
    // The macro's file moving on doesn't stand in the way of other changes.
    go(&v, "Save.swp", "new-revision", "");
    let again = serde_json::to_value(&kept).unwrap();
    assert!(set_actions(&v, "release", again).is_ok());
}

#[test]
fn actions_are_checked_and_their_numbers_stay() {
    let (_dir, v) = vault();
    for bad in [
        json!({"name": "A", "kind": "pdf", "applies_to": ["part"]}),
        json!({"name": "A", "kind": "step", "options": {"command": "x"}}),
        json!({"name": "A", "kind": "stl", "options": {"quality": "best"}}),
        json!({"name": "A", "kind": "step", "name_pattern": r"..\{name}"}),
        json!({"name": "A", "kind": "step", "name_pattern": "{path}"}),
        json!({"name": "A", "kind": "macro"}),
        json!({"id": 7, "name": "A", "kind": "step"}),
    ] {
        let refused = set_actions(&v, "release", json!([bad]));
        assert!(refused.is_err(), "{bad}");
    }
    let id = |w: vault::Workflow| {
        let release = w.transitions.into_iter().find(|t| t.key == "release");
        release.unwrap().actions[0].id
    };
    let step = json!([{"name": "STEP", "kind": "step"}]);
    let first = id(set_actions(&v, "release", step.clone()).unwrap());
    // Setting another transition leaves these as they are.
    assert_eq!(id(set_actions(&v, "check", json!([])).unwrap()), first);
    set_actions(&v, "release", json!([])).unwrap();
    assert!(id(set_actions(&v, "release", step).unwrap()) > first);
}

/// So that a PDF shows the initials.
#[test]
fn a_release_with_new_content_leaves_its_jobs_for_the_new_version() {
    let (_dir, v) = vault();
    set_actions(&v, "release", json!([{"name": "STEP", "kind": "step"}])).unwrap();
    add(&v, "P.SLDPRT");
    go(&v, "P.SLDPRT", "check", "Checked");
    go(&v, "P.SLDPRT", "approve", "Approved");
    let release = v.workflow().unwrap().transitions;
    let release = release.iter().find(|t| t.key == "release").unwrap().id;
    let change = serde_json::from_value(json!({
        "transition": release, "files": ["P.SLDPRT"], "updates": [{"name": "P.SLDPRT",
            "version": 1, "checksum": sum(b"signed").to_string(), "size": 6}]}))
    .unwrap();
    let boss = signed_in(&v, "boss");
    v.release_with_content(&boss, &change, &b"signed"[..])
        .unwrap();
    assert_eq!((one(&v).version, one(&v).revision), (2, Some(0)));
}

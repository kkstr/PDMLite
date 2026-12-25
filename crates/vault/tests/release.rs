//! Releasing with new content: the approval written into the files, all in one step or not at all.

use std::collections::BTreeMap;

use tempfile::TempDir;
use vault::{
    Actor, CheckIn, Checksum, ContentRelease, ContentUpdate, Error, KeyInfo, NewUser, Reference,
    Said, Vault, Which,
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

fn signed_in(v: &Vault, name: &str, groups: &[i64]) -> KeyInfo {
    let password = a_password();
    let user = NewUser {
        username: name.into(),
        full_name: String::new(),
        password: password.clone(),
        groups: groups.to_vec(),
        initials: String::new(),
    };
    v.add_user(&pc(), &user).unwrap();
    let key = v.sign_in(name, &password, name, true).unwrap().key;
    v.authenticate(&key).unwrap().unwrap()
}

fn uses(names: &[&str]) -> CheckIn {
    let references = names.iter().map(|name| Reference {
        name: name.to_string(),
        version: None,
        quantity: 2,
        configuration: None,
    });
    CheckIn {
        references: Some(references.collect()),
        card: BTreeMap::from([("Description".into(), "Frame".into())]),
        ..Default::default()
    }
}

fn go(v: &Vault, name: &str, key: &'static str, step: &str) {
    let values = [
        (format!("{step} By"), "ab".to_owned()),
        (format!("{step} Date"), "2026-01-02".to_owned()),
    ];
    let said = Said {
        comment: None,
        values: values.into(),
    };
    v.transition(&pc(), name, Which::Key(key), &said).unwrap();
}

fn approve(v: &Vault, name: &str) {
    go(v, name, "check", "Checked");
    go(v, name, "approve", "Approved");
}

/// A vault with an assembly of one part, and someone who may do everything.
fn vault() -> (TempDir, Vault, KeyInfo) {
    let dir = TempDir::new().unwrap();
    let v = Vault::create(&dir.path().join("vault")).unwrap();
    v.add(&pc(), "P.SLDPRT", &b"part"[..], &CheckIn::default())
        .unwrap();
    v.add(&pc(), "A.SLDASM", &b"assembly"[..], &uses(&["P.SLDPRT"]))
        .unwrap();
    let boss = signed_in(&v, "boss", &[1]);
    (dir, v, boss)
}

fn release_id(v: &Vault) -> i64 {
    let workflow = v.workflow().unwrap();
    let release = workflow.transitions.iter().find(|t| t.key == "release");
    release.unwrap().id
}

fn update(name: &str, version: u32, content: &str) -> ContentUpdate {
    let (checksum, size) = Checksum::of(content.as_bytes()).unwrap();
    ContentUpdate {
        name: name.into(),
        version,
        made_from: None,
        checksum,
        size,
        written: BTreeMap::from([
            ("Checked By".into(), "AB".into()),
            ("Approved Date".into(), "2026-01-02".into()),
            ("Revision".into(), "0".into()),
            ("Watermark".into(), String::new()),
            ("Project Path".into(), "Jigs".into()),
        ]),
        configurations: None,
        active_configuration: None,
    }
}

fn release(v: &Vault, files: &[&str], updates: Vec<ContentUpdate>) -> ContentRelease {
    ContentRelease {
        transition: release_id(v),
        files: files.iter().map(|name| name.to_string()).collect(),
        values: BTreeMap::new(),
        comment: None,
        updates,
    }
}

/// Everything that a refused request must leave alone.
fn state(v: &Vault) -> impl PartialEq + std::fmt::Debug {
    let files = v.files().unwrap();
    let histories: Vec<_> = files.iter().map(|f| v.history(&f.name).unwrap()).collect();
    let revisions: Vec<_> = files
        .iter()
        .map(|f| v.revisions(&f.name).unwrap())
        .collect();
    (files, histories, revisions, v.log(0).unwrap())
}

fn refused(v: &Vault, key: &KeyInfo, change: &ContentRelease, content: &str) -> Error {
    let before = state(v);
    let error = v.release_with_content(key, change, content.as_bytes());
    let error = error.unwrap_err();
    assert_eq!(state(v), before, "{error}");
    error
}

fn content(v: &Vault, name: &str) -> String {
    let mut content = Vec::new();
    v.read(&v.version(name, None).unwrap(), &mut content)
        .unwrap();
    String::from_utf8(content).unwrap()
}

#[test]
fn an_assembly_and_its_part_are_released_with_what_was_written() {
    let (_dir, v, boss) = vault();
    approve(&v, "P.SLDPRT");
    approve(&v, "A.SLDASM");
    // The parent is named and sent first, and still ends up using the new part.
    let change = release(
        &v,
        &["A.SLDASM", "P.SLDPRT"],
        vec![
            update("A.SLDASM", 1, "assembly, signed"),
            update("P.SLDPRT", 1, "part, signed"),
        ],
    );
    let sent = "assembly, signedpart, signed";
    let done = v
        .release_with_content(&boss, &change, sent.as_bytes())
        .unwrap();
    let names: Vec<_> = done.iter().map(|f| (f.name.as_str(), f.revision)).collect();
    assert_eq!(names, [("A.SLDASM", Some(0)), ("P.SLDPRT", Some(0))]);
    assert_eq!(content(&v, "A.SLDASM"), "assembly, signed");
    assert_eq!(content(&v, "P.SLDPRT"), "part, signed");
    let used = v.references("A.SLDASM", None).unwrap();
    assert_eq!((used[0].version, used[0].quantity), (2, 2));
    assert_eq!(v.revisions("P.SLDPRT").unwrap()[0].version, 2);
    let version = &v.history("A.SLDASM").unwrap()[0];
    assert_eq!(
        version.comment,
        "Approval written into the file, from version 1"
    );
    let card = v.card("A.SLDASM", None).unwrap();
    assert_eq!(card.fields["Description"], "Frame");
    assert_eq!(card.fields["Approved By"], "AB");
    assert!(v.verify().unwrap().problems.is_empty());
}

#[test]
fn a_parent_without_new_content_still_gets_the_new_part() {
    let (_dir, v, boss) = vault();
    approve(&v, "P.SLDPRT");
    approve(&v, "A.SLDASM");
    let change = release(
        &v,
        &["P.SLDPRT", "A.SLDASM"],
        vec![update("P.SLDPRT", 1, "part, signed")],
    );
    v.release_with_content(&boss, &change, &b"part, signed"[..])
        .unwrap();
    assert_eq!(content(&v, "A.SLDASM"), "assembly");
    assert_eq!(v.references("A.SLDASM", None).unwrap()[0].version, 2);
    let version = &v.history("A.SLDASM").unwrap()[0];
    assert_eq!(version.comment, "References updated, from version 1");
}

/// The part was released with its approval written in, and the assembly was built before that.
#[test]
fn what_was_built_from_the_approved_version_can_still_be_released() {
    let (_dir, v, boss) = vault();
    approve(&v, "P.SLDPRT");
    let change = release(&v, &["P.SLDPRT"], vec![update("P.SLDPRT", 1, "signed")]);
    v.release_with_content(&boss, &change, &b"signed"[..])
        .unwrap();
    approve(&v, "A.SLDASM");
    v.change_state(&pc(), "A.SLDASM", vault::Action::Release)
        .unwrap();
}

#[test]
fn nothing_changes_when_one_file_fails_halfway() {
    let (_dir, v, boss) = vault();
    approve(&v, "P.SLDPRT");
    // The part would go through. The assembly hasn't been approved.
    let change = release(
        &v,
        &["P.SLDPRT", "A.SLDASM"],
        vec![
            update("P.SLDPRT", 1, "part, signed"),
            update("A.SLDASM", 1, "assembly, signed"),
        ],
    );
    let mut change = change;
    change.updates[1].written.clear();
    let error = refused(&v, &boss, &change, "part, signedassembly, signed");
    assert!(error.to_string().contains("A.SLDASM"), "{error}");
}

#[test]
fn what_is_not_as_it_was_is_refused() {
    let (_dir, v, boss) = vault();
    approve(&v, "P.SLDPRT");
    let good = release(&v, &["P.SLDPRT"], vec![update("P.SLDPRT", 1, "signed")]);

    let error = refused(&v, &boss, &good, "forged");
    assert!(matches!(error, Error::ChecksumMismatch { .. }), "{error}");

    let mut wrong = good.clone();
    let written = &mut wrong.updates[0].written;
    written.insert("Checked By".into(), "ZZ".into());
    let error = refused(&v, &boss, &wrong, "signed");
    assert!(matches!(error, Error::Conflict(_)), "{error}");

    let mut wrong = good.clone();
    let written = &mut wrong.updates[0].written;
    written.insert("Material".into(), "Gold".into());
    let error = refused(&v, &boss, &wrong, "signed");
    assert!(matches!(error, Error::Invalid(_)), "{error}");

    // A step that releases nothing takes no content.
    let mut wrong = good.clone();
    let workflow = v.workflow().unwrap();
    let back = workflow
        .transitions
        .iter()
        .find(|t| t.key == "approve-back");
    wrong.transition = back.unwrap().id;
    let error = refused(&v, &boss, &wrong, "signed");
    assert!(matches!(error, Error::Invalid(_)), "{error}");

    let mut wrong = good.clone();
    wrong.updates[0].name = "A.SLDASM".into();
    let error = refused(&v, &boss, &wrong, "signed");
    assert!(matches!(error, Error::Invalid(_)), "{error}");

    let mut wrong = good.clone();
    wrong.updates.clear();
    refused(&v, &boss, &wrong, "");
}

#[test]
fn a_newer_version_than_the_one_written_into_is_not_replaced() {
    let (_dir, v, boss) = vault();
    approve(&v, "P.SLDPRT");
    let change = release(&v, &["P.SLDPRT"], vec![update("P.SLDPRT", 1, "signed")]);
    // Meanwhile it is sent back, changed and approved again.
    let back = Said {
        comment: Some("one more hole".into()),
        ..Default::default()
    };
    v.transition(&pc(), "P.SLDPRT", Which::Key("approve-back"), &back)
        .unwrap();
    v.check_out(&pc(), "P.SLDPRT").unwrap();
    v.check_in(&pc(), "P.SLDPRT", &b"part 2"[..], &CheckIn::default())
        .unwrap();
    approve(&v, "P.SLDPRT");
    let error = refused(&v, &boss, &change, "signed");
    assert!(error.to_string().contains("version 2"), "{error}");
}

#[test]
fn only_who_may_release_brings_content() {
    let (_dir, v, _) = vault();
    approve(&v, "P.SLDPRT");
    let change = release(&v, &["P.SLDPRT"], vec![update("P.SLDPRT", 1, "signed")]);
    let reading =
        serde_json::from_value(serde_json::json!({"name": "Readers", "rights": ["view"]}));
    let readers = v.add_group(&pc(), &reading.unwrap()).unwrap().id;
    let reader = signed_in(&v, "reader", &[readers]);
    let error = refused(&v, &reader, &change, "signed");
    assert!(matches!(error, Error::Forbidden(_)), "{error}");
}

/// The assembly still records version 1 of its part, and both are approved.
#[test]
fn a_part_that_was_revised_is_released_with_its_assembly_in_either_order() {
    for files in [["A.SLDASM", "P.SLDPRT"], ["P.SLDPRT", "A.SLDASM"]] {
        let (_dir, v, boss) = vault();
        approve(&v, "P.SLDPRT");
        v.transition(&pc(), "P.SLDPRT", Which::Key("release"), &Said::default())
            .unwrap();
        v.transition(
            &pc(),
            "P.SLDPRT",
            Which::Key("new-revision"),
            &Said::default(),
        )
        .unwrap();
        v.check_out(&pc(), "P.SLDPRT").unwrap();
        v.check_in(&pc(), "P.SLDPRT", &b"changed"[..], &CheckIn::default())
            .unwrap();
        approve(&v, "P.SLDPRT");
        approve(&v, "A.SLDASM");
        let mut part = update("P.SLDPRT", 2, "with approval");
        part.written = BTreeMap::new();
        let change = release(&v, &files, vec![part]);
        let done = v
            .release_with_content(&boss, &change, &b"with approval"[..])
            .unwrap();
        assert!(done.iter().all(|f| f.state_name == "Released"), "{files:?}");
    }
}

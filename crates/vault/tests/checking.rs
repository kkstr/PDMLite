//! Checking and approving: the values they ask for, what clears them, and who may give them.

use std::collections::BTreeMap;

use serde_json::{Value, json};
use tempfile::TempDir;
use vault::{
    Action, Actor, CheckIn, Error, KeyInfo, NewUser, Reference, Said, Vault, Which, WorkflowInput,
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

fn vault() -> (TempDir, Vault) {
    let dir = TempDir::new().unwrap();
    let v = Vault::create(&dir.path().join("vault")).unwrap();
    (dir, v)
}

fn add(v: &Vault, name: &str, check_in: &CheckIn) {
    v.add(&pc(), name, name.as_bytes(), check_in).unwrap();
}

fn said(values: &[(&str, &str)]) -> Said {
    Said {
        comment: None,
        values: values
            .iter()
            .map(|(name, value)| (name.to_string(), value.to_string()))
            .collect(),
    }
}

fn because(comment: &str) -> Said {
    Said {
        comment: Some(comment.into()),
        ..Default::default()
    }
}

fn checked(initials: &str) -> Said {
    said(&[("Checked By", initials), ("Checked Date", "2026-01-02")])
}

fn approved(initials: &str) -> Said {
    said(&[("Approved By", initials), ("Approved Date", "2026-01-03")])
}

fn go(v: &Vault, name: &str, key: &'static str, said: &Said) {
    v.transition(&pc(), name, Which::Key(key), said).unwrap();
}

fn release(v: &Vault, name: &str) {
    go(v, name, "check", &checked("ab"));
    go(v, name, "approve", &approved("cd"));
    go(v, name, "release", &Said::default());
}

/// The four values on the card of a version, empty where there is none.
fn signatures(v: &Vault, name: &str, version: u32) -> [String; 4] {
    let card = v.card(name, Some(version)).unwrap();
    ["Checked By", "Checked Date", "Approved By", "Approved Date"]
        .map(|field| card.fields.get(field).cloned().unwrap_or_default())
}

const NONE: [&str; 4] = ["", "", "", ""];
const BOTH: [&str; 4] = ["AB", "2026-01-02", "CD", "2026-01-03"];

fn refused(v: &Vault, name: &str, key: &'static str, said: &Said) -> String {
    let before = (v.file(name).unwrap(), v.state_changes(name).unwrap());
    let error = v.transition(&pc(), name, Which::Key(key), said);
    let error = error.unwrap_err().to_string();
    let after = (v.file(name).unwrap(), v.state_changes(name).unwrap());
    assert_eq!(after, before, "{error}");
    error
}

#[test]
fn releasing_from_in_work_says_what_comes_first() {
    let (_dir, v) = vault();
    add(&v, "P.txt", &CheckIn::default());
    let error = v.change_state(&pc(), "P.txt", Action::Release);
    let error = error.unwrap_err();
    assert!(matches!(error, Error::Conflict(_)));
    assert!(
        error
            .to_string()
            .contains("checked and approved first: release is possible from Approved"),
        "{error}"
    );
}

#[test]
fn what_is_asked_has_to_be_given_and_make_sense() {
    let (_dir, v) = vault();
    add(&v, "P.txt", &CheckIn::default());
    let missing = refused(&v, "P.txt", "check", &Said::default());
    assert!(missing.contains("Checked by is missing"), "{missing}");
    let missing = refused(&v, "P.txt", "check", &said(&[("Checked By", "ab")]));
    assert!(missing.contains("Checked on is missing"), "{missing}");
    for date in ["2099-01-01", "2026-02-30", "02/01/2026", "today", " "] {
        let values = said(&[("Checked By", "ab"), ("Checked Date", date)]);
        refused(&v, "P.txt", "check", &values);
    }
    for initials in ["", "abcdef", "a1", "a b"] {
        let values = said(&[("Checked By", initials), ("Checked Date", "2026-01-02")]);
        refused(&v, "P.txt", "check", &values);
    }
    let other = said(&[
        ("Checked By", "ab"),
        ("Checked Date", "2026-01-02"),
        ("Material", "Gold"),
    ]);
    let message = refused(&v, "P.txt", "check", &other);
    assert!(message.contains("doesn't ask for Material"), "{message}");

    go(&v, "P.txt", "check", &checked("ab"));
    assert_eq!(signatures(&v, "P.txt", 1), ["AB", "2026-01-02", "", ""]);
    let message = refused(&v, "P.txt", "check-back", &because("  "));
    assert!(message.contains("needs a comment"), "{message}");
}

#[test]
fn only_a_change_of_state_sets_the_four() {
    let (_dir, v) = vault();
    for field in ["Checked By", "checked date", "Approved By", "Approved Date"] {
        let card = CheckIn {
            card: BTreeMap::from([(field.to_owned(), "XY".to_owned())]),
            ..Default::default()
        };
        let result = v.add(&pc(), "P.txt", &b"1"[..], &card);
        assert!(matches!(result, Err(Error::VaultField(_))), "{field}");
        let configured = CheckIn {
            configurations: serde_json::from_value(
                json!({"configurations": {"One": {field: "XY"}}}),
            )
            .unwrap(),
            ..Default::default()
        };
        let result = v.add(&pc(), "P.SLDPRT", &b"1"[..], &configured);
        assert!(matches!(result, Err(Error::VaultField(_))), "{field}");
    }
    assert!(v.files().unwrap().is_empty());
}

#[test]
fn going_back_to_work_clears_the_card_and_history_keeps_it() {
    let (_dir, v) = vault();
    add(&v, "P.txt", &CheckIn::default());

    go(&v, "P.txt", "check", &checked("ab"));
    go(&v, "P.txt", "check-back", &because("wrong hole"));
    assert_eq!(signatures(&v, "P.txt", 1), NONE);
    go(&v, "P.txt", "check", &checked("ab"));
    go(&v, "P.txt", "approve", &approved("cd"));
    go(&v, "P.txt", "approve-back", &because("wrong material"));
    assert_eq!(signatures(&v, "P.txt", 1), NONE);
    release(&v, "P.txt");
    assert_eq!(signatures(&v, "P.txt", 1), BOTH);

    // A new revision starts with nothing, and the released version keeps what it had.
    go(&v, "P.txt", "new-revision", &Said::default());
    assert_eq!(signatures(&v, "P.txt", 1), NONE);
    v.check_out(&pc(), "P.txt").unwrap();
    v.check_in(&pc(), "P.txt", &b"two"[..], &CheckIn::default())
        .unwrap();
    assert_eq!(signatures(&v, "P.txt", 1), BOTH);
    assert_eq!(signatures(&v, "P.txt", 2), NONE);

    let history = v.state_changes("P.txt").unwrap();
    let first_check = &history[0];
    assert_eq!(first_check.values["Checked By"], "AB");
    assert_eq!(first_check.user, "k");
    let sent_back = &history[1];
    assert_eq!(sent_back.values["Checked By"], "");
    assert_eq!(sent_back.comment.as_deref(), Some("wrong hole"));
    let new_revision = history.last().unwrap();
    assert_eq!(new_revision.values.len(), 4);
}

#[test]
fn a_minor_edit_is_checked_again_and_stays_approved() {
    let (_dir, v) = vault();
    add(&v, "P.txt", &CheckIn::default());
    release(&v, "P.txt");
    go(&v, "P.txt", "minor-edit", &Said::default());
    assert_eq!(signatures(&v, "P.txt", 1), ["", "", "CD", "2026-01-03"]);
    v.check_out(&pc(), "P.txt").unwrap();
    v.check_in(&pc(), "P.txt", &b"two"[..], &CheckIn::default())
        .unwrap();
    let missing = refused(&v, "P.txt", "finish-minor-edit", &Said::default());
    assert!(missing.contains("Checked by is missing"), "{missing}");
    go(&v, "P.txt", "finish-minor-edit", &checked("ef"));
    assert_eq!(
        signatures(&v, "P.txt", 2),
        ["EF", "2026-01-02", "CD", "2026-01-03"]
    );
    // The revision before the small fix still says who checked that one.
    assert_eq!(signatures(&v, "P.txt", 1), BOTH);
}

/// An assembly and its parts in one step, in any order, and all or none.
#[test]
fn several_files_move_together_or_not_at_all() {
    let (_dir, v) = vault();
    add(&v, "P.SLDPRT", &CheckIn::default());
    add(&v, "Q.SLDPRT", &CheckIn::default());
    let uses = CheckIn {
        references: Some(
            ["P.SLDPRT", "Q.SLDPRT"]
                .map(|name| Reference {
                    name: name.into(),
                    version: None,
                    quantity: 1,
                    configuration: None,
                })
                .into(),
        ),
        ..Default::default()
    };
    add(&v, "A.SLDASM", &uses);
    let key = signed_in(&v, "boss", &[1]);
    let names = ["A.SLDASM", "P.SLDPRT", "Q.SLDPRT"].map(String::from);
    let many = |key: &KeyInfo, which, said: &Said| {
        v.transition_many_for(key, &names, Which::Key(which), said)
    };
    let states = || names.clone().map(|name| v.file(&name).unwrap().state_key);

    many(&key, "check", &checked("ab")).unwrap();
    many(&key, "approve", &approved("cd")).unwrap();
    v.transition_for(
        &key,
        "Q.SLDPRT",
        Which::Key("approve-back"),
        &because("not yet"),
    )
    .unwrap();
    // One of them isn't approved, so none is released.
    let error = many(&key, "release", &Said::default()).unwrap_err();
    assert!(error.to_string().contains("Q.SLDPRT"), "{error}");
    assert_eq!(states(), ["approved", "approved", "in_work"]);
    assert!(v.revisions("P.SLDPRT").unwrap().is_empty());

    v.transition_for(&key, "Q.SLDPRT", Which::Key("check"), &checked("ab"))
        .unwrap();
    v.transition_for(&key, "Q.SLDPRT", Which::Key("approve"), &approved("cd"))
        .unwrap();
    let released = many(&key, "release", &Said::default()).unwrap();
    assert_eq!(released[0].name, "A.SLDASM");
    assert_eq!(states(), ["released", "released", "released"]);
}

fn signed_in(v: &Vault, name: &str, groups: &[i64]) -> KeyInfo {
    let password = a_password();
    let user = NewUser {
        username: name.into(),
        full_name: String::new(),
        password: password.clone(),
        groups: groups.to_vec(),
        initials: "xy".into(),
    };
    assert_eq!(v.add_user(&pc(), &user).unwrap().initials, "XY");
    let key = v.sign_in(name, &password, name, true).unwrap().key;
    v.authenticate(&key).unwrap().unwrap()
}

#[test]
fn a_transition_can_be_refused_to_whoever_checked() {
    let (_dir, v) = vault();
    add(&v, "P.txt", &CheckIn::default());
    let mut workflow: Value = serde_json::to_value(v.workflow().unwrap()).unwrap();
    let transitions = workflow["transitions"].as_array_mut().unwrap();
    let approve = transitions.iter_mut().find(|t| t["key"] == "approve");
    approve.unwrap()["not_by_checker"] = json!(true);
    let input: WorkflowInput = serde_json::from_value(workflow).unwrap();
    v.set_workflow(&pc(), &input).unwrap();

    let anna = signed_in(&v, "anna", &[1]);
    let bo = signed_in(&v, "bo", &[1]);
    let approve =
        |key: &KeyInfo| v.transition_for(key, "P.txt", Which::Key("approve"), &approved("cd"));
    v.transition_for(&anna, "P.txt", Which::Key("check"), &checked("ab"))
        .unwrap();
    assert!(matches!(approve(&anna), Err(Error::Forbidden(_))));
    approve(&bo).unwrap();
}

#[test]
fn only_variables_that_a_transition_sets_can_be_asked_for() {
    let (_dir, v) = vault();
    let mut workflow: Value = serde_json::to_value(v.workflow().unwrap()).unwrap();
    workflow["transitions"][0]["asks"] = json!([{"variable": "Material", "label": "Material"}]);
    let input: WorkflowInput = serde_json::from_value(workflow).unwrap();
    let error = v.set_workflow(&pc(), &input).unwrap_err().to_string();
    assert!(error.contains("only a transition sets"), "{error}");
}

//! A workflow that an administrator has changed.

use serde_json::{Value, json};
use tempfile::TempDir;
use vault::{
    Action, Actor, Error, KeyInfo, NewUser, Reference, State, StateKind, Vault, Which,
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

fn vault() -> (TempDir, Vault) {
    let dir = TempDir::new().unwrap();
    let v = Vault::create(&dir.path().join("vault")).unwrap();
    (dir, v)
}

fn current(v: &Vault) -> Value {
    serde_json::to_value(v.workflow().unwrap()).unwrap()
}

fn set(v: &Vault, workflow: &Value) -> vault::Result<vault::Workflow> {
    let input: WorkflowInput = serde_json::from_value(workflow.clone()).unwrap();
    v.set_workflow(&pc(), &input)
}

fn add(v: &Vault, name: &str) {
    v.add(&pc(), name, name.as_bytes(), &Default::default())
        .unwrap();
}

fn key(v: &Vault, name: &str, groups: &[i64]) -> KeyInfo {
    let password = a_password();
    let user = NewUser {
        username: name.into(),
        full_name: String::new(),
        password: password.clone(),
        groups: groups.to_vec(),
    };
    v.add_user(&pc(), &user).unwrap();
    let key = v.sign_in(name, &password, name, true).unwrap().key;
    v.authenticate(&key).unwrap().unwrap()
}

/// Today's workflow with a locked approval step between In Work and Released.
fn with_approval(v: &Vault, approvers: &[i64]) -> Value {
    let mut w = current(v);
    let states = w["states"].as_array_mut().unwrap();
    states.push(json!({"id": -1, "name": "For Approval", "kind": "locked"}));
    let transitions = w["transitions"].as_array_mut().unwrap();
    // The old release goes from the approval step now.
    transitions[0]["from"] = json!(-1);
    transitions[0]["groups"] = json!(approvers);
    transitions.push(json!({"name": "Submit", "from": "in_work", "to": -1, "effect": "none"}));
    transitions.push(json!({"name": "Send back", "from": -1, "to": "in_work", "effect": "none"}));
    w
}

#[test]
fn it_starts_as_the_four_states_and_six_moves() {
    let (_dir, v) = vault();
    let w = v.workflow().unwrap();
    let states: Vec<_> = w.states.iter().map(|s| (s.key.as_str(), s.kind)).collect();
    assert_eq!(
        states,
        [
            ("in_work", StateKind::Editable),
            ("released", StateKind::Released),
            ("minor_edit", StateKind::Editable),
            ("obsolete", StateKind::Obsolete),
        ]
    );
    let keys: Vec<_> = w.transitions.iter().map(|t| t.key.as_str()).collect();
    assert_eq!(keys, Action::ALL.map(Action::key));
    assert!(w.transitions.iter().all(|t| t.groups.is_empty()));
    // Sent back as it was read, it is accepted and changes nothing but the number.
    let again = set(&v, &current(&v)).unwrap();
    assert_eq!((again.states, again.transitions), (w.states, w.transitions));
    assert_eq!(again.changed, w.changed + 1);
}

#[test]
fn the_next_revision_is_told() {
    let (_dir, v) = vault();
    add(&v, "P.txt");
    let next = || v.file("P.txt").unwrap().next_revision.unwrap();
    let go = |action| {
        v.change_state(&pc(), "P.txt", action).unwrap();
    };
    assert_eq!(next(), 0);
    go(Action::Release);
    assert_eq!(next(), 1);
    go(Action::MinorEdit);
    assert_eq!(next(), 0);
    go(Action::FinishMinorEdit);
    go(Action::NewRevision);
    assert_eq!(next(), 1);
}

#[test]
fn a_locked_approval_step_can_be_added() {
    let (_dir, v) = vault();
    add(&v, "P.txt");
    let group = serde_json::from_value(json!({"name": "Approvers", "rights": ["view"]})).unwrap();
    let approvers = v.add_group(&pc(), &group).unwrap().id;
    let author = key(&v, "author", &[2]);
    let approver = key(&v, "approver", &[approvers]);
    let workflow = set(&v, &with_approval(&v, &[approvers])).unwrap();
    let transition = |name: &str| {
        workflow
            .transitions
            .iter()
            .find(|t| t.name == name)
            .unwrap()
            .id
    };
    let usable = |key| -> Vec<String> {
        v.transitions_for(key, "P.txt")
            .unwrap()
            .into_iter()
            .map(|t| t.name)
            .collect()
    };
    assert_eq!(usable(&author), ["Submit"]);
    // Membership is enough for a transition with groups, and not enough for one without.
    assert!(usable(&approver).is_empty());
    let refused = v.transition_for(&approver, "P.txt", Which::Id(transition("Submit")), None);
    assert!(matches!(refused, Err(Error::Forbidden(_))));
    let submitted = v
        .transition_for(
            &author,
            "P.txt",
            Which::Id(transition("Submit")),
            Some(" please "),
        )
        .unwrap();
    assert_eq!(submitted.state_name, "For Approval");
    assert_eq!(submitted.state_key, "for_approval");
    assert_eq!(submitted.state_kind, StateKind::Locked);
    // An older program takes it for Released, so it doesn't offer to change it.
    assert_eq!(submitted.state, State::Released);
    assert_eq!(submitted.next_revision, Some(0));
    let refused = v.check_out(&pc(), "P.txt");
    assert!(matches!(refused, Err(Error::NotEditable { .. })));

    // An assembly that uses it can't be released while it waits.
    let uses = vault::CheckIn {
        references: Some(vec![Reference {
            name: "P.txt".into(),
            version: None,
            quantity: 1,
        }]),
        ..Default::default()
    };
    v.add(&pc(), "A.txt", &b"a"[..], &uses).unwrap();
    let submit = Which::Id(transition("Submit"));
    v.transition_for(&author, "A.txt", submit, None).unwrap();
    let release = Which::Action(Action::Release);
    let refused = v.transition_for(&approver, "A.txt", release, None);
    assert!(refused.unwrap_err().to_string().contains("For Approval"));

    let refused = v.transition_for(&author, "P.txt", release, None);
    assert!(matches!(refused, Err(Error::Forbidden(_))));
    let released = v.transition_for(&approver, "P.txt", release, None).unwrap();
    assert_eq!(
        (released.state, released.revision),
        (State::Released, Some(0))
    );
    v.transition_for(&approver, "A.txt", release, None).unwrap();

    // The log says what things were called then, also after they are renamed.
    let mut renamed = current(&v);
    renamed["states"][4]["name"] = json!("Waiting");
    set(&v, &renamed).unwrap();
    let changes = v.state_changes("P.txt").unwrap();
    let first = &changes[0];
    assert_eq!(first.transition.as_deref(), Some("Submit"));
    assert_eq!(first.from.as_deref(), Some("In Work"));
    assert_eq!(first.to.as_deref(), Some("For Approval"));
    assert_eq!(first.comment.as_deref(), Some("please"));
    assert_eq!(changes.len(), 2);
    let long = "x".repeat(1001);
    let new_revision = Which::Action(Action::NewRevision);
    let refused = v.transition_for(&author, "P.txt", new_revision, Some(&long));
    assert!(matches!(refused, Err(Error::Invalid(_))));
}

#[test]
fn a_workflow_is_checked_as_a_whole() {
    let (_dir, v) = vault();
    let refused = |change: &dyn Fn(&mut Value), words: &str| {
        let mut w = current(&v);
        change(&mut w);
        let message = set(&v, &w).unwrap_err().to_string();
        assert!(message.contains(words), "{message}");
    };
    refused(&|w| w["states"][0]["kind"] = json!("locked"), "editable");
    refused(
        &|w| {
            w["states"]
                .as_array_mut()
                .unwrap()
                .push(json!({"name": "Alone", "kind": "locked"}))
        },
        "can't be reached",
    );
    refused(
        &|w| {
            w["states"]
                .as_array_mut()
                .unwrap()
                .push(json!({"name": "RELEASED", "kind": "locked"}))
        },
        "two states",
    );
    refused(
        &|w| w["transitions"][1]["effect"] = json!("release"),
        "releases",
    );
    refused(
        &|w| w["transitions"][0]["effect"] = json!("none"),
        "that releases",
    );
    // In Work could then be released either way.
    refused(
        &|w| {
            w["transitions"].as_array_mut().unwrap().push(
                json!({"name": "Fix", "from": "in_work", "to": "released", "effect": "keep_revision"}),
            );
        },
        "both",
    );
    refused(&|w| w["transitions"][0]["groups"] = json!([99]), "no group");
    refused(
        &|w| w["transitions"][0]["from"] = json!("nowhere"),
        "isn't there",
    );
    let mut stale = current(&v);
    stale["changed"] = json!(0);
    assert!(matches!(set(&v, &stale), Err(Error::Changed)));
    assert_eq!(v.workflow().unwrap().changed, 1);

    // What a newer program might add is never taken and ignored.
    let mut newer = current(&v);
    newer["transitions"][0]["actions"] = json!([]);
    assert!(serde_json::from_value::<WorkflowInput>(newer).is_err());
}

#[test]
fn states_with_files_stay_and_ids_are_kept() {
    let (_dir, v) = vault();
    add(&v, "P.txt");
    v.change_state(&pc(), "P.txt", Action::Release).unwrap();
    v.change_state(&pc(), "P.txt", Action::Retire).unwrap();

    let mut w = current(&v);
    w["states"][3]["kind"] = json!("locked");
    let message = set(&v, &w).unwrap_err().to_string();
    assert!(message.contains("1 file is in it"), "{message}");
    let mut w = current(&v);
    w["states"].as_array_mut().unwrap().remove(3);
    w["transitions"].as_array_mut().unwrap().truncate(4);
    assert!(matches!(set(&v, &w), Err(Error::Conflict(_))));

    // Once it is empty, leaving it out retires it, with the moves to and from it.
    v.change_state(&pc(), "P.txt", Action::Reinstate).unwrap();
    let after = set(&v, &w).unwrap();
    assert!(
        after
            .states
            .iter()
            .find(|s| s.key == "obsolete")
            .unwrap()
            .retired
    );
    let retire = after
        .transitions
        .iter()
        .find(|t| t.key == "retire")
        .unwrap();
    assert!(retire.retired);
    assert_eq!(retire.id, 5);
    let refused = v.change_state(&pc(), "P.txt", Action::Retire);
    assert!(refused.unwrap_err().to_string().contains("retired"));

    // A new one gets a number that was never used.
    let mut w = current(&v);
    w["transitions"]
        .as_array_mut()
        .unwrap()
        .push(json!({"name": "Release", "from": "released", "to": "in_work", "effect": "none"}));
    let after = set(&v, &w).unwrap();
    let new = after
        .transitions
        .iter()
        .find(|t| t.key == "release-2")
        .unwrap();
    assert_eq!(new.id, 7);
}

#[test]
fn a_group_named_by_a_transition_stays() {
    let (_dir, v) = vault();
    let group = serde_json::from_value(json!({"name": "Approvers", "rights": []})).unwrap();
    let id = v.add_group(&pc(), &group).unwrap().id;
    let mut w = current(&v);
    w["transitions"][0]["groups"] = json!([id]);
    set(&v, &w).unwrap();
    let refused = v.delete_group(&pc(), id);
    assert!(matches!(refused, Err(Error::Conflict(_))));
    let mut w = current(&v);
    w["transitions"][0]["groups"] = json!([]);
    set(&v, &w).unwrap();
    v.delete_group(&pc(), id).unwrap();
}

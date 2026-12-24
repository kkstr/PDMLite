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
        initials: String::new(),
    };
    v.add_user(&pc(), &user).unwrap();
    let key = v.sign_in(name, &password, name, true).unwrap().key;
    v.authenticate(&key).unwrap().unwrap()
}

/// Changes the workflow to release straight from In Work, without checking and approving.
fn simple(v: &Vault) {
    let mut w = current(v);
    w["states"]
        .as_array_mut()
        .unwrap()
        .retain(|s| s["key"] != "checked" && s["key"] != "approved");
    let transitions = w["transitions"].as_array_mut().unwrap();
    let steps = ["check", "approve", "check-back", "approve-back"];
    transitions.retain(|t| !steps.iter().any(|key| t["key"] == *key));
    for t in transitions {
        if t["key"] == "release" {
            t["from"] = json!("in_work");
        }
        t["asks"] = json!([]);
    }
    set(v, &w).unwrap();
}

/// The state or transition with this key.
fn by_key<'a>(workflow: &'a mut Value, list: &str, key: &str) -> &'a mut Value {
    let list = workflow[list].as_array_mut().unwrap();
    list.iter_mut().find(|entry| entry["key"] == key).unwrap()
}

/// The workflow without checking and approving, with a locked approval step between In Work and Released.
fn with_approval(v: &Vault, approvers: &[i64]) -> Value {
    let mut w = current(v);
    let states = w["states"].as_array_mut().unwrap();
    states.push(json!({"id": -1, "name": "For Approval", "kind": "locked"}));
    let transitions = w["transitions"].as_array_mut().unwrap();
    // The old release goes from the approval step now.
    let release = transitions
        .iter_mut()
        .find(|t| t["key"] == "release")
        .unwrap();
    release["from"] = json!(-1);
    release["groups"] = json!(approvers);
    transitions.push(json!({"name": "Submit", "from": "in_work", "to": -1, "effect": "none"}));
    transitions.push(json!({"name": "Send back", "from": -1, "to": "in_work", "effect": "none"}));
    w
}

#[test]
fn it_starts_with_checking_and_approving_before_release() {
    let (_dir, v) = vault();
    let w = v.workflow().unwrap();
    let states: Vec<_> = w.states.iter().map(|s| (s.key.as_str(), s.kind)).collect();
    assert_eq!(
        states,
        [
            ("in_work", StateKind::Editable),
            ("checked", StateKind::Locked),
            ("approved", StateKind::Locked),
            ("released", StateKind::Released),
            ("minor_edit", StateKind::Editable),
            ("obsolete", StateKind::Obsolete),
        ]
    );
    let keys: Vec<_> = w.transitions.iter().map(|t| t.key.as_str()).collect();
    assert_eq!(
        keys,
        [
            "check",
            "approve",
            "release",
            "check-back",
            "approve-back",
            "new-revision",
            "minor-edit",
            "finish-minor-edit",
            "retire",
            "reinstate",
        ]
    );
    let asked: Vec<_> = w
        .transitions
        .iter()
        .flat_map(|t| t.asks.iter().map(|a| (t.key.as_str(), a.variable.as_str())))
        .collect();
    assert_eq!(
        asked,
        [
            ("check", "Checked By"),
            ("check", "Checked Date"),
            ("approve", "Approved By"),
            ("approve", "Approved Date"),
            ("finish-minor-edit", "Checked By"),
            ("finish-minor-edit", "Checked Date"),
        ]
    );
    assert!(w.transitions.iter().all(|t| t.groups.is_empty()));
    // Sent back as it was read, it is accepted and changes nothing but the number.
    let again = set(&v, &current(&v)).unwrap();
    assert_eq!((again.states, again.transitions), (w.states, w.transitions));
    assert_eq!(again.changed, w.changed + 1);
}

#[test]
fn the_next_revision_is_told() {
    let (_dir, v) = vault();
    simple(&v);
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
    simple(&v);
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
    let refused = v.transition_for(
        &approver,
        "P.txt",
        Which::Id(transition("Submit")),
        &Default::default(),
    );
    assert!(matches!(refused, Err(Error::Forbidden(_))));
    let submitted = v
        .transition_for(
            &author,
            "P.txt",
            Which::Id(transition("Submit")),
            &vault::Said {
                comment: Some(" please ".into()),
                ..Default::default()
            },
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
            configuration: None,
        }]),
        ..Default::default()
    };
    v.add(&pc(), "A.txt", &b"a"[..], &uses).unwrap();
    let submit = Which::Id(transition("Submit"));
    v.transition_for(&author, "A.txt", submit, &Default::default())
        .unwrap();
    let release = Which::Action(Action::Release);
    let refused = v.transition_for(&approver, "A.txt", release, &Default::default());
    assert!(refused.unwrap_err().to_string().contains("For Approval"));

    let refused = v.transition_for(&author, "P.txt", release, &Default::default());
    assert!(matches!(refused, Err(Error::Forbidden(_))));
    let released = v
        .transition_for(&approver, "P.txt", release, &Default::default())
        .unwrap();
    assert_eq!(
        (released.state, released.revision),
        (State::Released, Some(0))
    );
    v.transition_for(&approver, "A.txt", release, &Default::default())
        .unwrap();

    // The log says what things were called then, also after they are renamed.
    let mut renamed = current(&v);
    by_key(&mut renamed, "states", "for_approval")["name"] = json!("Waiting");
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
    let refused = v.transition_for(
        &author,
        "P.txt",
        new_revision,
        &vault::Said {
            comment: Some(long),
            ..Default::default()
        },
    );
    assert!(matches!(refused, Err(Error::Invalid(_))));
}

#[test]
fn a_workflow_is_checked_as_a_whole() {
    let (_dir, v) = vault();
    simple(&v);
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
        &|w| by_key(w, "transitions", "new-revision")["effect"] = json!("release"),
        "releases",
    );
    refused(
        &|w| by_key(w, "transitions", "release")["retired"] = json!(true),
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
    refused(
        &|w| by_key(w, "transitions", "release")["groups"] = json!([99]),
        "no group",
    );
    refused(
        &|w| by_key(w, "transitions", "release")["from"] = json!("nowhere"),
        "isn't there",
    );
    let mut stale = current(&v);
    stale["changed"] = json!(0);
    assert!(matches!(set(&v, &stale), Err(Error::Changed)));
    assert_eq!(v.workflow().unwrap().changed, 2);

    // What a newer program might add is never taken and ignored.
    let mut newer = current(&v);
    newer["transitions"][0]["timers"] = json!([]);
    assert!(serde_json::from_value::<WorkflowInput>(newer).is_err());
}

#[test]
fn states_with_files_stay_and_ids_are_kept() {
    let (_dir, v) = vault();
    simple(&v);
    add(&v, "P.txt");
    v.change_state(&pc(), "P.txt", Action::Release).unwrap();
    v.change_state(&pc(), "P.txt", Action::Retire).unwrap();

    let mut w = current(&v);
    by_key(&mut w, "states", "obsolete")["kind"] = json!("locked");
    let message = set(&v, &w).unwrap_err().to_string();
    assert!(message.contains("1 file is in it"), "{message}");
    let mut w = current(&v);
    let states = w["states"].as_array_mut().unwrap();
    states.retain(|s| s["key"] != "obsolete");
    let transitions = w["transitions"].as_array_mut().unwrap();
    transitions.retain(|t| t["key"] != "retire" && t["key"] != "reinstate");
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
    assert_eq!(new.id, 11);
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

#[test]
fn configurations_are_kept_with_their_version() {
    let (_dir, v) = vault();
    let stated = |value: Value| -> vault::Configurations { serde_json::from_value(value).unwrap() };
    let part = vault::CheckIn {
        configurations: stated(json!({
            "configurations": {"Short": {"material": "S355", "Description": ""}, "Long": {}},
            "active_configuration": "Long",
        })),
        ..Default::default()
    };
    v.add(&pc(), "P.SLDPRT", &b"p"[..], &part).unwrap();
    let used = |configuration: &str, quantity| Reference {
        name: "P.SLDPRT".into(),
        version: None,
        quantity,
        configuration: Some(configuration.into()),
    };
    let assembly = |references| vault::CheckIn {
        references: Some(references),
        ..Default::default()
    };
    let twice = assembly(vec![used("Short", 2), used("short", 1)]);
    let refused = v.add(&pc(), "A.SLDASM", &b"a"[..], &twice);
    assert!(matches!(refused, Err(Error::DuplicateReference(_))));
    let both = assembly(vec![used("Short", 2), used("Long", 3)]);
    v.add(&pc(), "A.SLDASM", &b"a"[..], &both).unwrap();
    let rows: Vec<_> = v
        .configured_references("A.SLDASM", None)
        .unwrap()
        .into_iter()
        .map(|r| (r.configuration.unwrap(), r.used.quantity))
        .collect();
    assert_eq!(rows, [("Long".to_owned(), 3), ("Short".to_owned(), 2)]);
    // Where only the files matter, they are counted together.
    assert_eq!(v.references("A.SLDASM", None).unwrap()[0].quantity, 5);
    assert_eq!(v.where_used("P.SLDPRT", None).unwrap()[0].quantity, 5);
    assert_eq!(v.with_references("A.SLDASM", None).unwrap().len(), 2);

    let card = v.card("P.SLDPRT", None).unwrap();
    assert_eq!(card.active_configuration.as_deref(), Some("Long"));
    assert_eq!(card.configurations["Short"]["Material"], "S355");
    assert_eq!(card.configurations["Short"].len(), 1);
    assert!(card.configurations["Long"].is_empty());

    // A check-in that says nothing about them keeps them, and one that does replaces them.
    v.check_out(&pc(), "P.SLDPRT").unwrap();
    v.check_in(&pc(), "P.SLDPRT", &b"p2"[..], &Default::default())
        .unwrap();
    assert_eq!(
        v.card("P.SLDPRT", None).unwrap().configurations,
        card.configurations
    );
    v.check_out(&pc(), "P.SLDPRT").unwrap();
    let only = vault::CheckIn {
        configurations: stated(json!({"configurations": {"Only": {}}})),
        ..Default::default()
    };
    v.check_in(&pc(), "P.SLDPRT", &b"p3"[..], &only).unwrap();
    let now = v.card("P.SLDPRT", None).unwrap();
    assert_eq!(now.configurations.keys().collect::<Vec<_>>(), ["Only"]);
    assert_eq!(now.active_configuration, None);
    assert_eq!(
        v.card("P.SLDPRT", Some(1)).unwrap().configurations,
        card.configurations
    );
    // A rename that stores a new version of the assembly keeps both rows.
    let change = vault::Relocation {
        moves: vec![vault::Move {
            name: "P.SLDPRT".into(),
            new_name: "Q.SLDPRT".into(),
            folder: String::new(),
        }],
        updates: vec![vault::Update {
            name: "A.SLDASM".into(),
            version: 1,
            checksum: vault::Checksum::of(&b"q"[..]).unwrap().0,
            size: 1,
        }],
    };
    v.relocate(&pc(), &change, &b"q"[..]).unwrap();
    assert_eq!(v.configured_references("A.SLDASM", None).unwrap().len(), 2);
    assert!(v.verify().unwrap().problems.is_empty());
}

#[test]
fn nothing_becomes_released_without_a_revision() {
    let (_dir, v) = vault();
    simple(&v);
    let mut w = current(&v);
    let transitions = w["transitions"].as_array_mut().unwrap();
    transitions
        .push(json!({"name": "Skip", "from": "in_work", "to": "released", "effect": "none"}));
    let message = set(&v, &w).unwrap_err().to_string();
    assert!(message.contains("has to release"), "{message}");

    // The long way round: to Obsolete, and reinstated from there.
    let mut w = current(&v);
    let transitions = w["transitions"].as_array_mut().unwrap();
    transitions
        .push(json!({"name": "Drop", "from": "in_work", "to": "obsolete", "effect": "none"}));
    set(&v, &w).unwrap();
    let drop = v.workflow().unwrap().transitions.last().unwrap().id;
    let boss = key(&v, "boss", &[1]);
    let go = |name: &str, which| v.transition_for(&boss, name, which, &Default::default());
    let reinstate = Which::Action(Action::Reinstate);
    let refused = |name: &str| {
        let message = go(name, reinstate).unwrap_err().to_string();
        assert!(message.contains("never released"), "{message}");
        assert_eq!(v.file(name).unwrap().state, State::Obsolete);
    };
    add(&v, "Never.txt");
    go("Never.txt", Which::Id(drop)).unwrap();
    refused("Never.txt");

    // Also when an older version was released.
    add(&v, "P.txt");
    go("P.txt", Which::Action(Action::Release)).unwrap();
    go("P.txt", Which::Action(Action::NewRevision)).unwrap();
    v.check_out(&pc(), "P.txt").unwrap();
    v.check_in(&pc(), "P.txt", &b"two"[..], &Default::default())
        .unwrap();
    go("P.txt", Which::Id(drop)).unwrap();
    refused("P.txt");

    // Retiring and reinstating a released file is as before.
    add(&v, "Q.txt");
    go("Q.txt", Which::Action(Action::Release)).unwrap();
    go("Q.txt", Which::Action(Action::Retire)).unwrap();
    let back = go("Q.txt", reinstate).unwrap();
    assert_eq!((back.state, back.revision), (State::Released, Some(0)));
}

#[test]
fn history_takes_the_user_from_the_key_and_not_from_a_name() {
    let (dir, mut v) = vault();
    let user = key(&v, "anna", &[2]).user_id;
    let actor = Actor {
        user: "anna".into(),
        computer: "SCRIPT".into(),
    };
    let by_hand = v.add_key(&actor, true).unwrap();
    let by_hand = v.authenticate(&by_hand).unwrap().unwrap();
    for (key, name) in [(by_hand, "hand.txt"), (key(&v, "bo", &[2]), "signed.txt")] {
        v.act_for(key.user_id);
        add(&v, name);
        v.check_out(&key.actor, name).unwrap();
    }
    assert!(user.is_some());
    let db = rusqlite::Connection::open(dir.path().join("vault/vault.db")).unwrap();
    for table in ["versions", "log", "checkouts"] {
        let ids: Vec<Option<i64>> = db
            .prepare(&format!("SELECT user_id FROM {table} ORDER BY rowid"))
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert!(ids.contains(&None), "{table}: {ids:?}");
        assert!(!ids.contains(&user), "{table}: {ids:?}");
        assert!(ids.iter().any(Option::is_some), "{table}: {ids:?}");
    }
}

#[test]
fn new_files_start_in_whatever_state_comes_first() {
    let (_dir, v) = vault();
    add(&v, "Before.SLDPRT");
    let mut w = current(&v);
    let first = json!({"id": -1, "name": "Reference File", "kind": "editable"});
    w["states"].as_array_mut().unwrap().insert(0, first);
    let start = json!({"name": "Start Work", "from": -1, "to": "in_work", "effect": "none"});
    w["transitions"].as_array_mut().unwrap().push(start);
    set(&v, &w).unwrap();

    add(&v, "P.SLDPRT");
    let state = |name: &str| v.file(name).unwrap().state_name;
    assert_eq!(state("Before.SLDPRT"), "In Work");
    assert_eq!(state("P.SLDPRT"), "Reference File");
    v.check_out(&pc(), "P.SLDPRT").unwrap();
    v.check_in(&pc(), "P.SLDPRT", &b"changed"[..], &Default::default())
        .unwrap();
    let boss = key(&v, "boss", &[1]);
    let steps = v.transitions_for(&boss, "P.SLDPRT").unwrap();
    let names: Vec<_> = steps.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["Start Work"]);
    let moved = v
        .transition_for(
            &boss,
            "P.SLDPRT",
            Which::Id(steps[0].id),
            &Default::default(),
        )
        .unwrap();
    assert_eq!(
        (moved.state_name.as_str(), moved.next_revision),
        ("In Work", Some(0))
    );
}

#[test]
fn what_a_step_asks_is_never_taken_for_nothing() {
    let (dir, v) = vault();
    let database = rusqlite::Connection::open(dir.path().join("vault").join("vault.db")).unwrap();
    database
        .execute("UPDATE transitions SET asks = '[{' WHERE key = 'check'", [])
        .unwrap();
    assert!(v.workflow().is_err());
}

//! Users, groups and rights, straight against the library.

use tempfile::TempDir;
use vault::{Actor, Error, GroupInput, NewUser, Right, User, UserInput, Vault};

/// Made as the test runs, so that no password is ever written down.
fn a_password() -> String {
    uuid::Uuid::new_v4().to_string()
}

fn admin() -> Actor {
    Actor {
        user: "k".into(),
        computer: "PC".into(),
    }
}

fn vault() -> (TempDir, Vault, String) {
    let dir = TempDir::new().unwrap();
    let v = Vault::create(&dir.path().join("vault")).unwrap();
    let password = a_password();
    v.set_password("k", &password).unwrap();
    (dir, v, password)
}

fn add(v: &Vault, name: &str, groups: &[i64]) -> vault::Result<User> {
    v.add_user(
        &admin(),
        &NewUser {
            username: name.into(),
            full_name: String::new(),
            password: a_password(),
            groups: groups.to_vec(),
        },
    )
}

fn input(user: &User) -> UserInput {
    UserInput {
        username: user.username.clone(),
        full_name: user.full_name.clone(),
        enabled: user.enabled,
        groups: user.groups.clone(),
        changed: user.changed,
    }
}

const ADMINISTRATORS: i64 = 1;

fn conflict<T: std::fmt::Debug>(result: vault::Result<T>) -> String {
    match result {
        Err(Error::Conflict(message)) => message,
        other => panic!("not refused as a clash: {other:?}"),
    }
}

#[test]
fn there_is_always_an_administrator() {
    let (_dir, v, _) = vault();
    let k = v.accounts().unwrap().remove(0);
    let other = add(&v, "other", &[]).unwrap();
    let k_now = || {
        v.accounts()
            .unwrap()
            .into_iter()
            .find(|u| u.id == k.id)
            .unwrap()
    };
    for change in [
        UserInput {
            enabled: false,
            ..input(&k_now())
        },
        UserInput {
            groups: Vec::new(),
            ..input(&k_now())
        },
    ] {
        let refused = v.change_user(&admin(), k.id, &change);
        assert!(matches!(refused, Err(Error::LastAdministrator)));
    }
    let administrators = v.groups().unwrap().remove(0);
    let empty = GroupInput {
        name: administrators.name,
        rights: administrators.rights,
        members: Some(Vec::new()),
        changed: Some(administrators.changed),
    };
    let refused = v.change_group(&admin(), ADMINISTRATORS, &empty);
    assert!(matches!(refused, Err(Error::LastAdministrator)));
    // Nothing of the refused changes stayed.
    assert_eq!(k_now().groups, [ADMINISTRATORS]);
    assert!(k_now().enabled);

    // With another one, the first can go.
    let change = UserInput {
        groups: vec![ADMINISTRATORS],
        ..input(&other)
    };
    v.change_user(&admin(), other.id, &change).unwrap();
    let change = UserInput {
        enabled: false,
        ..input(&k_now())
    };
    v.change_user(&admin(), k.id, &change).unwrap();
}

#[test]
fn two_changes_at_once_leave_an_administrator() {
    let (dir, v, _) = vault();
    let root = dir.path().join("vault");
    let first = v.accounts().unwrap().remove(0).id;
    let second = add(&v, "other", &[ADMINISTRATORS]).unwrap().id;
    for _ in 0..10 {
        let users = v.accounts().unwrap();
        let start = std::sync::Barrier::new(2);
        let disabled = std::thread::scope(|scope| {
            let tries: Vec<_> = [first, second]
                .map(|id| {
                    let (root, start) = (&root, &start);
                    let user = users.iter().find(|u| u.id == id).unwrap().clone();
                    scope.spawn(move || {
                        let v = Vault::open(root).unwrap();
                        start.wait();
                        let change = UserInput {
                            enabled: false,
                            ..input(&user)
                        };
                        v.change_user(&admin(), id, &change).is_ok()
                    })
                })
                .into_iter()
                .collect();
            tries
                .into_iter()
                .filter_map(|t| t.join().unwrap().then_some(()))
                .count()
        });
        assert_eq!(disabled, 1);
        let users = v.accounts().unwrap();
        assert_eq!(users.iter().filter(|u| u.enabled).count(), 1);
        let off = users.into_iter().find(|u| !u.enabled).unwrap();
        let change = UserInput {
            enabled: true,
            ..input(&off)
        };
        v.change_user(&admin(), off.id, &change).unwrap();
    }
}

#[test]
fn a_name_once_used_is_never_someone_elses() {
    let (_dir, v, _) = vault();
    let bob = add(&v, "Bob", &[]).unwrap();
    let change = UserInput {
        username: "Robert".into(),
        ..input(&bob)
    };
    let robert = v.change_user(&admin(), bob.id, &change).unwrap();
    assert!(conflict(add(&v, "bob", &[])).contains("Robert"));
    assert!(conflict(v.set_password("BOB", &a_password())).contains("Robert"));
    assert!(conflict(add(&v, "ROBERT", &[])).contains("already"));
    // The same person can take it back.
    let change = UserInput {
        username: "Bob".into(),
        ..input(&robert)
    };
    v.change_user(&admin(), bob.id, &change).unwrap();
}

#[test]
fn a_check_out_is_the_users_and_follows_a_new_name() {
    let (_dir, mut v, password) = vault();
    add(&v, "other", &[2]).unwrap();
    let k = v
        .accounts()
        .unwrap()
        .into_iter()
        .find(|u| u.username == "k")
        .unwrap();
    let theirs = Actor {
        user: "other".into(),
        computer: "PC".into(),
    };
    v.add(&admin(), "P.txt", &b"one"[..], &Default::default())
        .unwrap();
    // As a request with their own key does.
    v.act_for(Some(k.id));
    v.check_out(&admin(), "P.txt").unwrap();
    v.act_for(None);
    // Another user on the same computer can neither check in nor undo.
    let refused = v.check_in(&theirs, "P.txt", &b"two"[..], &Default::default());
    assert!(matches!(refused, Err(Error::CheckedOut { .. })));
    let refused = v.undo_check_out(&theirs, "P.txt", false);
    assert!(matches!(refused, Err(Error::CheckedOut { .. })));

    let change = UserInput {
        username: "Kay".into(),
        ..input(&k)
    };
    v.change_user(&admin(), k.id, &change).unwrap();
    assert_eq!(v.file("P.txt").unwrap().checkout.unwrap().user, "Kay");
    let key = v.sign_in("kay", &password, "PC", true);
    assert!(key.is_ok(), "the password goes with the user, not the name");
    let refused = v.check_in(&theirs, "P.txt", &b"two"[..], &Default::default());
    assert!(matches!(refused, Err(Error::CheckedOut { .. })));
    v.check_in(
        &key.unwrap().actor,
        "P.txt",
        &b"two"[..],
        &Default::default(),
    )
    .unwrap();
    // The history keeps the name it was made with.
    assert_eq!(v.history("P.txt").unwrap()[1].user, "k");
}

#[test]
fn rights_are_those_of_all_groups_together() {
    let (_dir, v, _) = vault();
    let group = |name: &str, rights: &[Right]| {
        let group = GroupInput {
            name: name.into(),
            rights: rights.to_vec(),
            members: None,
            changed: None,
        };
        v.add_group(&admin(), &group).unwrap()
    };
    let one = group("Deleters", &[Right::Delete]);
    let two = group("Viewers", &[Right::View]);
    let user = add(&v, "u", &[one.id, two.id]).unwrap();
    let password = a_password();
    v.reset_password(&admin(), user.id, &password).unwrap();
    let key = v.sign_in("u", &password, "PC", true).unwrap().key;
    let key = v.authenticate(&key).unwrap().unwrap();
    assert_eq!(v.rights(&key).unwrap(), [Right::View, Right::Delete].into());
    let reader = v.sign_in("u", &password, "web", false).unwrap().key;
    let reader = v.authenticate(&reader).unwrap().unwrap();
    assert_eq!(v.rights(&reader).unwrap(), [Right::View].into());

    assert!(conflict(v.delete_group(&admin(), one.id)).contains("members"));
    assert!(conflict(v.delete_group(&admin(), ADMINISTRATORS)).contains("can't be deleted"));
    let stale = GroupInput {
        name: "Deleters".into(),
        rights: Vec::new(),
        members: Some(Vec::new()),
        changed: Some(one.changed - 1),
    };
    assert!(matches!(
        v.change_group(&admin(), one.id, &stale),
        Err(Error::Changed)
    ));
}

#[test]
fn the_admin_log_names_no_password() {
    let (_dir, v, _) = vault();
    let password = a_password();
    let user = NewUser {
        username: "u".into(),
        full_name: "U".into(),
        password: password.clone(),
        groups: vec![2],
    };
    let user = v.add_user(&admin(), &user).unwrap();
    v.reset_password(&admin(), user.id, &password).unwrap();
    let log = v.admin_log(None, 100).unwrap();
    assert_eq!(log.len(), 3);
    assert_eq!(log[1].what, "added user u in Users");
    assert_eq!(log[1].user, "k");
    let all = format!("{log:?}");
    assert!(!all.contains(&password) && !all.contains("argon2"));
}

#[test]
fn folders_exist_also_when_empty() {
    let (_dir, v, _) = vault();
    assert_eq!(v.make_folder("Parts/Brackets").unwrap(), "Parts/Brackets");
    // The same folder, whatever the case, and it keeps its spelling.
    assert_eq!(
        v.make_folder(r"parts\brackets\Welded").unwrap(),
        "Parts/Brackets/Welded"
    );
    assert_eq!(v.make_folder("PARTS").unwrap(), "Parts");
    assert_eq!(
        v.folders().unwrap(),
        ["Parts", "Parts/Brackets", "Parts/Brackets/Welded"]
    );
    for bad in ["", "/", "a/../b", "CON", "a/~$x", "a:b"] {
        assert!(v.make_folder(bad).is_err(), "{bad}");
    }
    let refused = v.remove_folder("parts/brackets");
    assert!(conflict(refused).contains("not empty"));
    assert!(matches!(
        v.remove_folder("Nowhere"),
        Err(Error::NotFound(_))
    ));

    v.add(&admin(), "P.txt", &b"one"[..], &Default::default())
        .unwrap();
    v.move_to(&admin(), "P.txt", "parts/brackets/welded/Jig")
        .unwrap();
    assert_eq!(v.file("P.txt").unwrap().folder, "Parts/Brackets/Welded/Jig");
    assert!(conflict(v.remove_folder("Parts/Brackets/Welded/Jig")).contains("not empty"));
    // A folder stays when the last file leaves it.
    v.move_to(&admin(), "P.txt", "").unwrap();
    v.remove_folder("Parts/Brackets/Welded/Jig").unwrap();
    v.remove_folder("Parts/Brackets/Welded").unwrap();
    assert_eq!(v.folders().unwrap(), ["Parts", "Parts/Brackets"]);

    // A deleted file doesn't hold its folder, and brings it back.
    v.move_to(&admin(), "P.txt", "Parts/Brackets").unwrap();
    v.delete(&admin(), "P.txt").unwrap();
    v.remove_folder("Parts/Brackets").unwrap();
    v.remove_folder("Parts").unwrap();
    v.make_folder("PARTS").unwrap();
    v.recover(&admin(), "P.txt").unwrap();
    assert_eq!(v.file("P.txt").unwrap().folder, "PARTS/Brackets");
    assert_eq!(v.folders().unwrap(), ["PARTS", "PARTS/Brackets"]);
}

fn variable(name: &str) -> vault::VariableInput {
    serde_json::from_value(serde_json::json!({"name": name, "type": "text"})).unwrap()
}

fn card(fields: &[(&str, &str)]) -> vault::CheckIn {
    vault::CheckIn {
        card: fields
            .iter()
            .map(|&(field, value)| (field.to_owned(), value.to_owned()))
            .collect(),
        ..Default::default()
    }
}

fn input_of(v: &vault::Variable) -> vault::VariableInput {
    serde_json::from_value(serde_json::to_value(v).unwrap()).unwrap()
}

#[test]
fn variables_keep_their_values_through_renaming_and_retiring() {
    let (_dir, v, _) = vault();
    let built_in = v.variables().unwrap();
    let names: Vec<&str> = built_in.iter().map(|v| v.name.as_str()).collect();
    assert_eq!(names, vault::CARD_FIELDS);
    assert!(
        built_in
            .iter()
            .all(|v| v.built_in && !v.required_for_release)
    );

    let weight = v.add_variable(&admin(), &variable("Weight")).unwrap();
    v.add(
        &admin(),
        "P.SLDPRT",
        &b"one"[..],
        &card(&[("weight", "2"), ("Material", "S355")]),
    )
    .unwrap();
    let change = vault::VariableInput {
        name: "Mass".into(),
        property: Some(weight.property.clone()),
        ..input_of(&weight)
    };
    let mass = v.change_variable(&admin(), weight.id, &change).unwrap();
    assert_eq!(mass.property, "Weight");
    // The old name still means it, and no other variable can take it.
    assert!(conflict(v.add_variable(&admin(), &variable("WEIGHT"))).contains("was"));
    assert_eq!(v.card("P.SLDPRT", None).unwrap().fields["Mass"], "2");
    v.check_out(&admin(), "P.SLDPRT").unwrap();
    v.check_in(&admin(), "P.SLDPRT", &b"two"[..], &card(&[("Weight", "3")]))
        .unwrap();
    assert_eq!(v.card("P.SLDPRT", Some(1)).unwrap().fields["Mass"], "2");
    assert_eq!(v.card("P.SLDPRT", Some(2)).unwrap().fields["Mass"], "3");

    // Retired, it is still shown and still accepted.
    let change = vault::VariableInput {
        retired: true,
        ..input_of(&mass)
    };
    v.change_variable(&admin(), mass.id, &change).unwrap();
    assert_eq!(v.card("P.SLDPRT", Some(1)).unwrap().fields["Mass"], "2");
    v.check_out(&admin(), "P.SLDPRT").unwrap();
    v.check_in(&admin(), "P.SLDPRT", &b"three"[..], &card(&[("Mass", "4")]))
        .unwrap();

    let refused = v.add(&admin(), "Q.txt", &b"q"[..], &card(&[("Nothing", "x")]));
    assert!(matches!(refused, Err(Error::NoSuchField(_))));
    let material = built_in.iter().find(|v| v.name == "Material").unwrap();
    let change = vault::VariableInput {
        kind: vault::VariableType::Number,
        ..input_of(material)
    };
    assert!(conflict(v.change_variable(&admin(), material.id, &change)).contains("built in"));
    assert!(v.add_variable(&admin(), &variable("State")).is_err());

    let ordered = v
        .order_variables(&admin(), &[mass.id, material.id])
        .unwrap();
    assert_eq!(ordered[0].name, "Mass");
    assert_eq!(ordered[1].name, "Material");
    assert_eq!(ordered.len(), 11);
}

#[test]
fn a_required_variable_holds_back_a_release() {
    let (_dir, v, _) = vault();
    let material = v
        .variables()
        .unwrap()
        .into_iter()
        .find(|v| v.name == "Material")
        .unwrap();
    let change = vault::VariableInput {
        required_for_release: true,
        applies_to: Some(vec![vault::FileKind::Part]),
        ..input_of(&material)
    };
    v.change_variable(&admin(), material.id, &change).unwrap();
    v.add(&admin(), "P.SLDPRT", &b"p"[..], &Default::default())
        .unwrap();
    v.add(&admin(), "N.txt", &b"n"[..], &Default::default())
        .unwrap();
    let refused = v.change_state(&admin(), "P.SLDPRT", vault::Action::Release);
    let message = refused.unwrap_err().to_string();
    assert!(message.contains("Material is empty"), "{message}");
    // It doesn't apply to other files.
    v.change_state(&admin(), "N.txt", vault::Action::Release)
        .unwrap();
    v.check_out(&admin(), "P.SLDPRT").unwrap();
    v.check_in(
        &admin(),
        "P.SLDPRT",
        &b"p2"[..],
        &card(&[("Material", "S355")]),
    )
    .unwrap();
    v.change_state(&admin(), "P.SLDPRT", vault::Action::Release)
        .unwrap();
}

#[test]
fn the_admin_log_names_who_joined_and_left_a_group() {
    let (_dir, v, _) = vault();
    add(&v, "anna", &[2]).unwrap();
    let admins = || v.groups().unwrap().into_iter().find(|g| g.id == 1).unwrap();
    let anna = v
        .accounts()
        .unwrap()
        .into_iter()
        .find(|u| u.username == "anna")
        .unwrap();
    let change = |members: Vec<i64>| {
        let group = admins();
        let input = serde_json::from_value(serde_json::json!({
            "name": group.name, "rights": group.rights, "members": members,
            "changed": group.changed,
        }))
        .unwrap();
        v.change_group(&admin(), 1, &input).unwrap();
        v.admin_log(None, 1).unwrap().remove(0).what
    };
    let before = admins().members;
    let what = change([before.clone(), vec![anna.id]].concat());
    assert!(what.ends_with(", added anna"), "{what}");
    let what = change(before);
    assert!(what.ends_with(", removed anna"), "{what}");
}

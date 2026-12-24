//! A vault made by version 6 of the schema, which is what commit 9db09de writes, must open with
//! nothing lost. The database here is made from those schema files and filled by hand, so that the
//! new code has no part in making it.

use std::fs;
use std::path::Path;

use argon2::{Argon2, PasswordHasher};
use rusqlite::Connection;
use rusqlite::types::Value;
use tempfile::TempDir;
use vault::{Actor, Checksum, Right, State, Vault};

const OLD_SCHEMA: [&str; 6] = [
    include_str!("../src/schema_1.sql"),
    include_str!("../src/schema_2.sql"),
    include_str!("../src/schema_3.sql"),
    include_str!("../src/schema_4.sql"),
    include_str!("../src/schema_5.sql"),
    include_str!("../src/schema_6.sql"),
];

/// Made as the test runs, so that no password is ever written down.
fn a_password() -> String {
    uuid::Uuid::new_v4().to_string()
}

fn sum(content: &str) -> String {
    Checksum::of(content.as_bytes()).unwrap().0.to_string()
}

fn actor(user: &str, computer: &str) -> Actor {
    Actor {
        user: user.into(),
        computer: computer.into(),
    }
}

/// A vault with something in every table, and a few files in different states.
fn old_vault(root: &Path, database: &str, password: &str) {
    fs::create_dir_all(root.join("objects")).unwrap();
    fs::create_dir(root.join("incoming")).unwrap();
    for content in ["part 1", "part 2", "assembly", "drawing", "note"] {
        let sum = sum(content);
        fs::create_dir_all(root.join("objects").join(&sum[..2])).unwrap();
        fs::write(root.join("objects").join(&sum[..2]).join(&sum), content).unwrap();
    }
    let db = Connection::open(root.join(database)).unwrap();
    for schema in OLD_SCHEMA {
        db.execute_batch(schema).unwrap();
    }
    db.pragma_update(None, "application_id", 0x5044_4D4C)
        .unwrap();
    db.pragma_update(None, "user_version", 6).unwrap();
    let hash = Argon2::default()
        .hash_password(password.as_bytes())
        .unwrap()
        .to_string();
    db.execute(
        "INSERT INTO owner (id, username, password_hash) VALUES (1, 'Krístin', ?1)",
        [hash],
    )
    .unwrap();
    for (key, computer, user, signed_in, revoked) in [
        ("by hand", "SCRIPT", "k", 0, false),
        ("signed in", "PC", "Krístin", 1, false),
        ("signed out", "LAPTOP", "Krístin", 1, true),
    ] {
        db.execute(
            "INSERT INTO keys (key_hash, user, computer, can_write, signed_in, revoked_at)
             VALUES (?1, ?2, ?3, 1, ?4, CASE WHEN ?5 THEN '2026-01-01T00:00:00.000Z' END)",
            rusqlite::params![sum(key), user, computer, signed_in, revoked],
        )
        .unwrap();
    }
    db.execute_batch(&format!(
        "INSERT INTO files (uid, name, name_key, state, folder, part_number, deleted_at) VALUES
             ('1', 'P.SLDPRT', 'p.sldprt', 'released', 'Parts/Brackets', 1, NULL),
             ('2', 'A.SLDASM', 'a.sldasm', 'minor_edit', 'Parts', 2, NULL),
             ('3', 'P.SLDDRW', 'p.slddrw', 'obsolete', '', NULL, NULL),
             ('4', 'note.txt', 'note.txt', 'in_work', 'Notes', NULL, '2026-01-02T00:00:00.000Z');
         INSERT INTO versions (file_id, number, checksum, size, comment, user, computer) VALUES
             (1, 1, '{one}', 6, 'first', 'k', 'PC'), (1, 2, '{two}', 6, '', 'Krístin', 'PC'),
             (2, 1, '{asm}', 8, '', 'k', 'PC'), (3, 1, '{drw}', 7, '', 'k', 'PC'),
             (4, 1, '{note}', 4, '', 'k', 'PC');
         INSERT INTO version_references (parent_id, child_id, quantity, child_name) VALUES
             (3, 2, 4, 'P.SLDPRT'), (4, 2, 1, 'Old name.SLDPRT');
         INSERT INTO former_names VALUES ('old name.sldprt', 'Old name.SLDPRT', 1);
         INSERT INTO revisions (file_id, revision, version_id, user, computer) VALUES
             (1, 0, 2, 'k', 'PC'), (2, 0, 3, 'k', 'PC'), (3, 0, 4, 'k', 'PC');
         INSERT INTO card_values VALUES (2, 'Material', 'S355'), (2, 'Description', 'Bracket'),
             (3, 'Part Name', 'Frame');
         INSERT INTO checkouts (file_id, user, computer) VALUES (2, 'Krístin', 'PC');
         INSERT INTO log (user, computer, action, file_id, version_id, was) VALUES
             ('k', 'PC', 'add', 1, 1, NULL), ('k', 'PC', 'release', 1, 2, NULL),
             ('k', 'PC', 'rename', 1, NULL, 'Old name.SLDPRT');",
        one = sum("part 1"),
        two = sum("part 2"),
        asm = sum("assembly"),
        drw = sum("drawing"),
        note = sum("note"),
    ))
    .unwrap();
}

/// The columns of every table.
fn columns(database: &Path) -> Vec<(String, String)> {
    let db = Connection::open(database).unwrap();
    let mut query = db
        .prepare(
            "SELECT t.name, group_concat(c.name, ', ') FROM sqlite_schema t
             JOIN pragma_table_info(t.name) c WHERE t.type = 'table' AND t.name <> 'sqlite_sequence'
             GROUP BY t.name ORDER BY t.name",
        )
        .unwrap();
    let rows = query
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap();
    rows.map(Result::unwrap).collect()
}

fn rows(database: &Path, table: &str, columns: &str) -> Vec<Vec<Value>> {
    let db = Connection::open(database).unwrap();
    let mut query = db
        .prepare(&format!("SELECT {columns} FROM {table} ORDER BY 1, 2, 3"))
        .unwrap();
    let width = query.column_count();
    let rows = query
        .query_map([], |row| (0..width).map(|i| row.get(i)).collect())
        .unwrap();
    rows.map(Result::unwrap).collect()
}

#[test]
fn a_vault_from_9db09de_opens_with_nothing_lost() {
    let dir = TempDir::new().unwrap();
    let password = a_password();
    let root = dir.path().join("vault");
    old_vault(&root, "vault.db", &password);
    let database = root.join("vault.db");
    let before: Vec<_> = columns(&database)
        .into_iter()
        .filter(|(table, _)| table != "owner")
        .map(|(table, columns)| {
            let rows = rows(&database, &table, &columns);
            assert!(!rows.is_empty(), "nothing to lose in {table}");
            (table, columns, rows)
        })
        .collect();

    let v = Vault::open(&root).unwrap();
    for (table, columns, old) in before {
        assert_eq!(rows(&database, &table, &columns), old, "{table}");
    }
    assert!(v.verify().unwrap().problems.is_empty());
    assert_eq!(v.folders().unwrap(), ["Notes", "Parts", "Parts/Brackets"]);

    // The owner is the first administrator, with the same username and password.
    let users = v.accounts().unwrap();
    assert_eq!(users.len(), 1);
    assert_eq!(users[0].username, "Krístin");
    assert!(users[0].enabled);
    let groups = v.groups().unwrap();
    assert_eq!(groups[0].name, "Administrators");
    assert_eq!(groups[0].members, [users[0].id]);
    assert_eq!(groups[0].rights, Right::ALL);
    v.sign_in("krístin", &password, "NEW", true).unwrap();

    // Computers stay signed in, and keys made by hand keep working.
    let signed = v.authenticate("signed in").unwrap().unwrap();
    assert_eq!(signed.user_id, Some(users[0].id));
    assert!(v.me(&signed).unwrap().admin);
    let by_hand = v.authenticate("by hand").unwrap().unwrap();
    assert_eq!(by_hand.user_id, None);
    assert!(!v.me(&by_hand).unwrap().admin);
    assert!(v.authenticate("signed out").unwrap().is_none());

    // The files are as they were, and the check-out still lets its computer check in.
    let file = |name| v.file(name).unwrap();
    assert_eq!(file("P.SLDPRT").state, State::Released);
    assert_eq!(file("A.SLDASM").state, State::MinorEdit);
    assert_eq!(file("P.SLDDRW").state, State::Obsolete);
    assert!(file("note.txt").deleted);
    assert_eq!(
        v.card("P.SLDPRT", Some(2)).unwrap().fields["Material"],
        "S355"
    );
    let held = file("A.SLDASM").checkout.unwrap();
    assert_eq!(
        (held.user.as_str(), held.computer.as_str()),
        ("Krístin", "PC")
    );
    v.check_in(
        &actor("Krístin", "PC"),
        "A.SLDASM",
        &b"changed"[..],
        &vault::CheckIn {
            references: Some(Vec::new()),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(v.verify().unwrap().problems.is_empty());

    // Checking and approving are there now, and no file was moved for it.
    let states: Vec<_> = v.workflow().unwrap().states;
    let keys: Vec<_> = states.iter().map(|s| s.key.as_str()).collect();
    assert_eq!(
        keys,
        [
            "in_work",
            "checked",
            "approved",
            "released",
            "minor_edit",
            "obsolete"
        ]
    );
    // What showed as "Checked By" on a release is still there, on released and retired files.
    for (name, number) in [("P.SLDPRT", 2), ("P.SLDDRW", 1)] {
        let card = v.card(name, Some(number)).unwrap();
        let released = card.released.unwrap();
        assert_eq!(card.fields["Checked By"], released.user, "{name}");
        assert_eq!(card.fields["Checked Date"], released.at[..10], "{name}");
        assert!(!card.fields.contains_key("Approved By"), "{name}");
    }
    // A minor edit, now checked in, has yet to be checked.
    let edited = v.card("A.SLDASM", Some(2)).unwrap();
    assert!(!edited.fields.contains_key("Checked By"));

    // History is still only ever added to.
    v.set_password("Krístin", &a_password()).unwrap();
    let db = Connection::open(&database).unwrap();
    for change in [
        "DELETE FROM versions",
        "UPDATE log SET user = 'x'",
        "DELETE FROM revisions",
        "UPDATE card_values SET value = 'x'",
        "UPDATE version_references SET quantity = 9",
        "DELETE FROM version_references",
        "DELETE FROM former_names",
        "UPDATE admin_log SET what = 'x'",
    ] {
        assert!(db.execute(change, []).is_err(), "{change}");
    }
}

#[test]
fn a_backup_from_9db09de_is_restored() {
    let dir = TempDir::new().unwrap();
    let password = a_password();
    old_vault(&dir.path().join("backup"), "backup.db", &password);
    let restored = dir.path().join("restored");
    Vault::restore(&dir.path().join("backup"), &restored).unwrap();
    let v = Vault::open(&restored).unwrap();
    v.sign_in("Krístin", &password, "PC", true).unwrap();
    assert_eq!(v.files().unwrap().len(), 3);
}

/// A workflow that an administrator has changed is left as it is.
#[test]
fn a_changed_workflow_is_not_given_new_states() {
    let dir = TempDir::new().unwrap();
    let root = dir.path().join("vault");
    fs::create_dir_all(root.join("objects")).unwrap();
    fs::create_dir(root.join("incoming")).unwrap();
    let db = Connection::open(root.join("vault.db")).unwrap();
    let later = [
        include_str!("../src/schema_7.sql"),
        include_str!("../src/schema_8.sql"),
        include_str!("../src/schema_9.sql"),
        include_str!("../src/schema_10.sql"),
        include_str!("../src/schema_11.sql"),
    ];
    for schema in OLD_SCHEMA.iter().chain(&later) {
        db.execute_batch(schema).unwrap();
    }
    db.execute_batch("UPDATE states SET name = 'Frozen' WHERE key = 'released'")
        .unwrap();
    db.pragma_update(None, "application_id", 0x5044_4D4C)
        .unwrap();
    db.pragma_update(None, "user_version", 11).unwrap();
    drop(db);

    let v = Vault::open(&root).unwrap();
    let workflow = v.workflow().unwrap();
    assert_eq!(workflow.states.len(), 4);
    assert_eq!(workflow.states[1].name, "Frozen");
    assert!(workflow.transitions.iter().all(|t| t.asks.is_empty()));
    let variables = v.variables().unwrap();
    assert_eq!(variables.len(), vault::CARD_FIELDS.len());
}

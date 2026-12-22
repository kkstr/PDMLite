use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::Barrier;

use rusqlite::Connection;
use rusqlite::types::Value;
use tempfile::TempDir;
use vault::{Actor, CheckIn, Checksum, Error, Reference, Vault, Version};

struct Fixture {
    dir: TempDir,
    vault: Vault,
}

fn fixture() -> Fixture {
    let dir = TempDir::new().unwrap();
    let vault = Vault::create(&dir.path().join("vault")).unwrap();
    Fixture { dir, vault }
}

impl Fixture {
    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn object(&self, version: &Version) -> PathBuf {
        object(&self.path("vault"), version)
    }

    /// Two versions of a part, an assembly on each, and one file left checked out.
    fn fill(&self) {
        let v = &self.vault;
        v.add(&pc(), "Part.SLDPRT", &b"part 1"[..], &comment("first"))
            .unwrap();
        v.add(
            &pc(),
            "Asm.SLDASM",
            &b"asm 1"[..],
            &uses(&[("Part.SLDPRT", None, 4)]),
        )
        .unwrap();
        v.check_out(&pc(), "Part.SLDPRT").unwrap();
        v.check_in(&pc(), "Part.SLDPRT", &b"part 2"[..], &comment("æøå"))
            .unwrap();
        v.check_out(&pc(), "Asm.SLDASM").unwrap();
        v.check_in(
            &pc(),
            "Asm.SLDASM",
            &b"asm 2"[..],
            &uses(&[("part.sldprt", None, 2)]),
        )
        .unwrap();
        v.add(&pc(), "Empty.txt", io::empty(), &comment(""))
            .unwrap();
        v.check_out(&laptop(), "Part.SLDPRT").unwrap();
    }
}

fn object(root: &Path, version: &Version) -> PathBuf {
    let name = version.checksum.to_string();
    root.join("objects").join(&name[..2]).join(name)
}

fn pc() -> Actor {
    Actor {
        user: "k".into(),
        computer: "PC".into(),
    }
}

fn laptop() -> Actor {
    Actor {
        user: "k".into(),
        computer: "LAPTOP".into(),
    }
}

fn comment(text: &str) -> CheckIn {
    CheckIn {
        comment: text.into(),
        ..CheckIn::default()
    }
}

fn uses(references: &[(&str, Option<u32>, u32)]) -> CheckIn {
    let references = references
        .iter()
        .map(|&(name, version, quantity)| Reference {
            name: name.into(),
            version,
            quantity,
        });
    CheckIn {
        references: Some(references.collect()),
        ..CheckIn::default()
    }
}

fn content(vault: &Vault, name: &str, number: u32) -> Vec<u8> {
    let mut bytes = Vec::new();
    vault
        .read(&vault.version(name, Some(number)).unwrap(), &mut bytes)
        .unwrap();
    bytes
}

fn used(vault: &Vault, name: &str, number: u32) -> Vec<(String, u32, u32)> {
    let used = vault.references(name, Some(number)).unwrap();
    used.into_iter()
        .map(|u| (u.name, u.version, u.quantity))
        .collect()
}

/// Every row of every table, read without going through the vault code.
fn dump(database: &Path) -> Vec<(String, Vec<Vec<Value>>)> {
    let db = Connection::open(database).unwrap();
    let mut tables = db
        .prepare("SELECT name FROM sqlite_schema WHERE type = 'table' ORDER BY name")
        .unwrap();
    let tables = tables.query_map([], |row| row.get::<_, String>(0)).unwrap();
    tables
        .map(|table| {
            let table = table.unwrap();
            let mut query = db
                .prepare(&format!("SELECT * FROM {table} ORDER BY 1, 2"))
                .unwrap();
            let width = query.column_count();
            let rows = query
                .query_map([], |row| (0..width).map(|i| row.get(i)).collect())
                .unwrap()
                .map(Result::unwrap)
                .collect();
            (table, rows)
        })
        .collect()
}

/// Every file under a folder, with its content.
fn files(root: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut found = Vec::new();
    let mut folders = vec![root.to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else {
                found.push((
                    path.strip_prefix(root).unwrap().to_owned(),
                    fs::read(&path).unwrap(),
                ));
            }
        }
    }
    found.sort();
    found
}

#[test]
fn every_version_stays_retrievable() {
    let f = fixture();
    f.fill();
    assert_eq!(content(&f.vault, "Part.SLDPRT", 1), b"part 1");
    assert_eq!(content(&f.vault, "Part.SLDPRT", 2), b"part 2");
    assert_eq!(content(&f.vault, "Empty.txt", 1), b"");
    let history = f.vault.history("PART.sldprt").unwrap();
    let summary: Vec<_> = history
        .iter()
        .map(|v| (v.number, v.comment.as_str(), v.size))
        .collect();
    assert_eq!(summary, [(2, "æøå", 6), (1, "first", 6)]);
    assert!(f.vault.verify().unwrap().problems.is_empty());
}

#[test]
fn references_point_to_exact_versions() {
    let f = fixture();
    f.fill();
    assert_eq!(
        used(&f.vault, "Asm.SLDASM", 1),
        [("Part.SLDPRT".into(), 1, 4)]
    );
    assert_eq!(
        used(&f.vault, "Asm.SLDASM", 2),
        [("Part.SLDPRT".into(), 2, 2)]
    );
    let parents = f.vault.where_used("Part.SLDPRT", Some(1)).unwrap();
    assert_eq!(
        (parents.len(), parents[0].name.as_str(), parents[0].version),
        (1, "Asm.SLDASM", 1)
    );
}

#[test]
fn bad_references_are_refused_and_change_nothing() {
    let f = fixture();
    f.fill();
    f.vault.check_out(&pc(), "Asm.SLDASM").unwrap();
    let before = dump(&f.path("vault/vault.db"));
    let check_in = |details: &CheckIn| f.vault.check_in(&pc(), "Asm.SLDASM", &b"x"[..], details);

    assert!(matches!(
        check_in(&comment("")),
        Err(Error::ReferencesNotStated(_))
    ));
    assert!(matches!(
        check_in(&uses(&[("Gone.SLDPRT", None, 1)])),
        Err(Error::NoSuchFile(_))
    ));
    assert!(matches!(
        check_in(&uses(&[("Part.SLDPRT", Some(9), 1)])),
        Err(Error::NoSuchVersion { number: 9, .. })
    ));
    assert!(matches!(
        check_in(&uses(&[("asm.sldasm", None, 1)])),
        Err(Error::SelfReference(_))
    ));
    assert!(matches!(
        check_in(&uses(&[("Part.SLDPRT", None, 0)])),
        Err(Error::ZeroQuantity(_))
    ));
    assert!(matches!(
        check_in(&uses(&[
            ("Part.SLDPRT", Some(1), 1),
            ("PART.SLDPRT", Some(2), 1)
        ])),
        Err(Error::DuplicateReference(_))
    ));
    assert_eq!(dump(&f.path("vault/vault.db")), before);

    assert_eq!(check_in(&uses(&[])).unwrap().number, 3);
    assert!(used(&f.vault, "Asm.SLDASM", 3).is_empty());
}

#[test]
fn names_are_unique_whatever_their_case() {
    let f = fixture();
    f.vault
        .add(&pc(), "Bærearm.SLDPRT", &b"1"[..], &comment(""))
        .unwrap();
    let again = f
        .vault
        .add(&pc(), "BÆREARM.sldprt", &b"2"[..], &comment(""));
    assert!(matches!(again, Err(Error::NameTaken(name)) if name == "Bærearm.SLDPRT"));
    let escape = f.vault.add(&pc(), "../out.txt", &b"2"[..], &comment(""));
    assert!(matches!(escape, Err(Error::InvalidName { .. })));
}

#[test]
fn a_check_out_belongs_to_one_computer() {
    let f = fixture();
    let v = &f.vault;
    v.add(&pc(), "a", &b"1"[..], &comment("")).unwrap();
    let not_held = v.check_in(&pc(), "a", &b"2"[..], &comment(""));
    assert!(matches!(not_held, Err(Error::NotCheckedOut(_))));

    v.check_out(&pc(), "a").unwrap();
    let is_held = |result: Result<(), Error>| {
        assert!(matches!(result, Err(Error::CheckedOut { computer, .. }) if computer == "PC"));
    };
    is_held(v.check_out(&pc(), "a").map(drop));
    is_held(v.check_out(&laptop(), "a").map(drop));
    is_held(
        v.check_in(&laptop(), "a", &b"2"[..], &comment(""))
            .map(drop),
    );
    is_held(v.undo_check_out(&laptop(), "a", false));

    v.undo_check_out(&laptop(), "a", true).unwrap();
    let too_late = v.check_in(&pc(), "a", &b"2"[..], &comment(""));
    assert!(matches!(too_late, Err(Error::NotCheckedOut(_))));
    let nothing = v.undo_check_out(&pc(), "a", true);
    assert!(matches!(nothing, Err(Error::NotCheckedOut(_))));

    let log = v.log(0).unwrap();
    let actions: Vec<_> = log
        .iter()
        .map(|e| (e.seq, e.action.as_str(), e.version))
        .collect();
    assert_eq!(
        actions,
        [
            (1, "add", Some(1)),
            (2, "check_out", Some(1)),
            (3, "force_undo_check_out", None)
        ]
    );
    assert_eq!(v.log(2).unwrap().len(), 1);
}

#[test]
fn only_one_of_many_simultaneous_check_outs_wins() {
    let f = fixture();
    f.vault.add(&pc(), "a", &b"1"[..], &comment("")).unwrap();
    let root = f.path("vault");
    let barrier = Barrier::new(8);
    let wins = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..8)
            .map(|i| {
                let (root, barrier) = (&root, &barrier);
                scope.spawn(move || {
                    let vault = Vault::open(root).unwrap();
                    let actor = Actor {
                        user: "k".into(),
                        computer: format!("PC{i}"),
                    };
                    barrier.wait();
                    match vault.check_out(&actor, "a") {
                        Ok(_) => 1,
                        Err(Error::CheckedOut { .. }) => 0,
                        Err(e) => panic!("{e}"),
                    }
                })
            })
            .collect();
        threads.into_iter().map(|t| t.join().unwrap()).sum::<u32>()
    });
    assert_eq!(wins, 1);
}

/// Gives some content and then fails, like a dropped connection.
struct Broken(bool);

impl Read for Broken {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.0 {
            return Err(io::Error::other("connection lost"));
        }
        self.0 = true;
        buffer[..4].copy_from_slice(b"half");
        Ok(4)
    }
}

#[test]
fn a_failed_upload_changes_nothing() {
    let f = fixture();
    f.vault.add(&pc(), "a", &b"1"[..], &comment("")).unwrap();
    f.vault.check_out(&pc(), "a").unwrap();
    let (rows, stored) = (
        dump(&f.path("vault/vault.db")),
        files(&f.path("vault/objects")),
    );

    let broken = f.vault.check_in(&pc(), "a", Broken(false), &comment(""));
    assert!(matches!(broken, Err(Error::Io { .. })));
    let expected = Some(Checksum::of(&b"sent"[..]).unwrap().0);
    let garbled = CheckIn {
        expected,
        ..CheckIn::default()
    };
    let garbled = f.vault.check_in(&pc(), "a", &b"received"[..], &garbled);
    assert!(matches!(garbled, Err(Error::ChecksumMismatch { .. })));

    assert_eq!(dump(&f.path("vault/vault.db")), rows);
    assert_eq!(files(&f.path("vault/objects")), stored);
    assert!(files(&f.path("vault/incoming")).is_empty());
    // Still checked out, so trying again works.
    assert_eq!(
        f.vault
            .check_in(&pc(), "a", &b"2"[..], &comment(""))
            .unwrap()
            .number,
        2
    );
}

#[test]
fn damage_is_reported_never_handed_out_and_repaired_by_a_good_copy() {
    let f = fixture();
    let good = f.vault.add(&pc(), "a", &b"good"[..], &comment("")).unwrap();
    let lost = f.vault.add(&pc(), "b", &b"lost"[..], &comment("")).unwrap();
    fs::write(f.object(&good), b"goof").unwrap();
    fs::remove_file(f.object(&lost)).unwrap();

    let health = f.vault.verify().unwrap();
    assert_eq!(
        (health.files_checked, health.problems.len()),
        (2, 2),
        "{health:?}"
    );
    for version in [&good, &lost] {
        assert!(matches!(
            f.vault.read(version, io::sink()),
            Err(Error::Damaged { .. })
        ));
    }
    let backup = f.path("backup");
    assert!(matches!(
        f.vault.back_up(&backup),
        Err(Error::Damaged { .. })
    ));
    assert!(!backup.exists());

    f.vault
        .add(&pc(), "copy of a", &b"good"[..], &comment(""))
        .unwrap();
    f.vault
        .add(&pc(), "copy of b", &b"lost"[..], &comment(""))
        .unwrap();
    assert!(f.vault.verify().unwrap().problems.is_empty());
}

#[test]
fn the_database_refuses_to_rewrite_history() {
    let f = fixture();
    f.fill();
    let db = Connection::open(f.path("vault/vault.db")).unwrap();
    for sql in [
        "UPDATE versions SET checksum = checksum",
        "DELETE FROM versions",
        "UPDATE version_references SET quantity = 9",
        "DELETE FROM version_references",
        "UPDATE log SET user = 'x'",
        "DELETE FROM log",
    ] {
        let error = db.execute(sql, []).unwrap_err().to_string();
        assert!(error.contains("never changed"), "{sql}: {error}");
    }
}

/// Build step 2 in the spec is done when this passes.
#[test]
fn a_restored_backup_matches_the_original() {
    let f = fixture();
    f.fill();
    let (vault, backup, restored) = (f.path("vault"), f.path("backup"), f.path("restored"));
    let rows = dump(&vault.join("vault.db"));
    let stored = files(&vault.join("objects"));
    assert_eq!(stored.len(), 5);

    f.vault.back_up(&backup).unwrap();
    let backup_before = files(&backup);

    // Changes after the backup must not reach it.
    f.vault
        .add(&pc(), "Later.txt", &b"later"[..], &comment(""))
        .unwrap();
    // The original is gone, as it would be after a disk failure.
    drop(f.vault);
    fs::remove_dir_all(&vault).unwrap();

    let health = Vault::restore(&backup, &restored).unwrap();
    assert_eq!(health.files_checked, 5);
    assert_eq!(
        files(&backup),
        backup_before,
        "restoring must not change the backup"
    );
    assert_eq!(dump(&restored.join("vault.db")), rows);
    assert_eq!(files(&restored.join("objects")), stored);

    // And it is a working vault, down to the check-out that was open at the time.
    let v = Vault::open(&restored).unwrap();
    assert_eq!(content(&v, "Part.SLDPRT", 1), b"part 1");
    assert_eq!(used(&v, "Asm.SLDASM", 1), [("Part.SLDPRT".into(), 1, 4)]);
    assert_eq!(
        v.check_in(&laptop(), "Part.SLDPRT", &b"part 3"[..], &comment(""))
            .unwrap()
            .number,
        3
    );
}

#[test]
fn a_backup_made_during_check_ins_is_consistent() {
    let f = fixture();
    let root = f.path("vault");
    f.vault.add(&pc(), "a", &b"0"[..], &comment("")).unwrap();
    std::thread::scope(|scope| {
        let writer = scope.spawn(|| {
            let vault = Vault::open(&root).unwrap();
            for i in 1..40 {
                vault.check_out(&pc(), "a").unwrap();
                vault
                    .check_in(&pc(), "a", i.to_string().as_bytes(), &comment(""))
                    .unwrap();
            }
        });
        for i in 0..4 {
            let (backup, restored) = (f.path(&format!("b{i}")), f.path(&format!("r{i}")));
            f.vault.back_up(&backup).unwrap();
            Vault::restore(&backup, &restored).unwrap();
        }
        writer.join().unwrap();
    });
}

#[test]
fn damaged_backups_are_not_restored() {
    let f = fixture();
    let version = f.vault.add(&pc(), "a", &b"good"[..], &comment("")).unwrap();
    f.vault.back_up(&f.path("backup")).unwrap();
    fs::write(object(&f.path("backup"), &version), b"bad!").unwrap();
    let result = Vault::restore(&f.path("backup"), &f.path("restored"));
    assert!(matches!(result, Err(Error::Damaged { .. })));
    assert!(!f.path("restored").exists());
    // Nothing half-made is left lying around either.
    assert_eq!(fs::read_dir(f.dir.path()).unwrap().count(), 2);
}

#[test]
fn existing_folders_are_never_overwritten_or_confused() {
    let f = fixture();
    let vault = f.path("vault");
    f.vault.back_up(&f.path("backup")).unwrap();
    assert!(matches!(
        Vault::create(&vault),
        Err(Error::DestinationInUse(_))
    ));
    assert!(matches!(
        f.vault.back_up(&vault),
        Err(Error::DestinationInUse(_))
    ));
    assert!(matches!(
        Vault::restore(&f.path("backup"), &vault),
        Err(Error::DestinationInUse(_))
    ));
    assert!(matches!(
        Vault::open(&f.path("backup")),
        Err(Error::IsABackup(_))
    ));
    assert!(matches!(
        Vault::restore(&vault, &f.path("new")),
        Err(Error::NotABackup(_))
    ));
    assert!(matches!(
        Vault::open(f.dir.path()),
        Err(Error::NotAVault(_))
    ));

    fs::create_dir(f.path("empty")).unwrap();
    Vault::create(&f.path("empty")).unwrap();
}

#[test]
fn foreign_and_newer_databases_are_refused() {
    let f = fixture();
    let database = f.path("vault/vault.db");
    let db = Connection::open(&database).unwrap();
    db.pragma_update(None, "user_version", 99).unwrap();
    assert!(matches!(
        Vault::open(&f.path("vault")),
        Err(Error::TooNew { found: 99, .. })
    ));
    db.pragma_update(None, "application_id", 1).unwrap();
    assert!(matches!(
        Vault::open(&f.path("vault")),
        Err(Error::NotAVault(_))
    ));
}

#[test]
fn deleting_hides_a_file_and_loses_nothing() {
    let f = fixture();
    let v = &f.vault;
    f.fill();
    let names = |files: Vec<vault::FileInfo>| files.into_iter().map(|f| f.name).collect::<Vec<_>>();

    assert!(matches!(
        v.delete(&pc(), "Part.SLDPRT"),
        Err(Error::CheckedOut { .. })
    ));
    v.undo_check_out(&laptop(), "Part.SLDPRT", false).unwrap();
    let used = v.delete(&pc(), "Part.SLDPRT");
    assert!(matches!(used, Err(Error::StillUsed { parent, .. }) if parent == "Asm.SLDASM"));

    v.delete(&pc(), "asm.sldasm").unwrap();
    v.delete(&pc(), "Part.SLDPRT").unwrap();
    assert_eq!(names(v.files().unwrap()), ["Empty.txt"]);
    assert_eq!(
        names(v.deleted_files().unwrap()),
        ["Asm.SLDASM", "Part.SLDPRT"]
    );

    let is_deleted = |result: Result<(), Error>| assert!(matches!(result, Err(Error::Deleted(_))));
    is_deleted(v.delete(&pc(), "Part.SLDPRT"));
    is_deleted(v.check_out(&pc(), "Part.SLDPRT").map(drop));
    is_deleted(
        v.add(&pc(), "part.sldprt", &b"new"[..], &comment(""))
            .map(drop),
    );
    let new_use = v.add(
        &pc(),
        "B.SLDASM",
        &b"b"[..],
        &uses(&[("Part.SLDPRT", None, 1)]),
    );
    is_deleted(new_use.map(drop));
    // Recovering an assembly whose part is still deleted would leave it pointing at nothing.
    is_deleted(v.recover(&pc(), "Asm.SLDASM"));

    assert_eq!(content(v, "Part.SLDPRT", 1), b"part 1");
    f.vault.back_up(&f.path("backup")).unwrap();
    Vault::restore(&f.path("backup"), &f.path("restored")).unwrap();
    let v = Vault::open(&f.path("restored")).unwrap();
    v.recover(&pc(), "Part.SLDPRT").unwrap();
    v.recover(&pc(), "Asm.SLDASM").unwrap();
    assert!(matches!(
        v.recover(&pc(), "Asm.SLDASM"),
        Err(Error::NotDeleted(_))
    ));
    assert_eq!(v.check_out(&pc(), "Part.SLDPRT").unwrap().number, 2);
    assert_eq!(names(v.files().unwrap()).len(), 3);
}

#[test]
fn an_assembly_comes_with_the_exact_versions_it_used() {
    let f = fixture();
    let v = &f.vault;
    f.fill();
    let set = |name, number| {
        let files = v.with_references(name, number).unwrap();
        files
            .into_iter()
            .map(|(name, v)| (name, v.number))
            .collect::<Vec<_>>()
    };
    let part = |number| ("Part.SLDPRT".to_owned(), number);
    assert_eq!(
        set("asm.sldasm", Some(1)),
        [("Asm.SLDASM".into(), 1), part(1)]
    );
    assert_eq!(set("Asm.SLDASM", None), [("Asm.SLDASM".into(), 2), part(2)]);

    // The part is reached twice, directly and through the sub-assembly, but is wanted once.
    let top = uses(&[("Asm.SLDASM", None, 1), ("Part.SLDPRT", None, 1)]);
    v.add(&pc(), "Top.SLDASM", &b"top"[..], &top).unwrap();
    assert_eq!(set("Top.SLDASM", None).len(), 3);

    let mixed = uses(&[("Asm.SLDASM", None, 1), ("Part.SLDPRT", Some(1), 1)]);
    v.add(&pc(), "Mixed.SLDASM", &b"mixed"[..], &mixed).unwrap();
    assert!(matches!(
        v.with_references("Mixed.SLDASM", None),
        Err(Error::MixedVersions {
            first: 1,
            second: 2,
            ..
        })
    ));
}

/// Vaults and backups made before a schema change must keep working after it.
#[test]
fn a_version_1_vault_and_backup_are_upgraded() {
    let f = fixture();
    for (folder, database) in [("old", "vault.db"), ("old backup", "backup.db")] {
        let root = f.path(folder);
        fs::create_dir_all(root.join("objects")).unwrap();
        fs::create_dir(root.join("incoming")).unwrap();
        let sum = Checksum::of(&b"old"[..]).unwrap().0.to_string();
        fs::create_dir(root.join("objects").join(&sum[..2])).unwrap();
        fs::write(root.join("objects").join(&sum[..2]).join(&sum), "old").unwrap();
        let db = Connection::open(root.join(database)).unwrap();
        db.execute_batch(include_str!("../src/schema_1.sql"))
            .unwrap();
        db.pragma_update(None, "application_id", 0x5044_4D4C)
            .unwrap();
        db.pragma_update(None, "user_version", 1).unwrap();
        db.execute_batch(&format!(
            "INSERT INTO files (uid, name, name_key) VALUES ('u', 'Old.txt', 'old.txt');
             INSERT INTO versions (file_id, number, checksum, size, comment, user, computer)
                 VALUES (1, 1, '{sum}', 3, 'made in v1', 'k', 'PC');"
        ))
        .unwrap();
    }
    Vault::restore(&f.path("old backup"), &f.path("restored")).unwrap();
    for folder in ["old", "restored"] {
        let v = Vault::open(&f.path(folder)).unwrap();
        assert_eq!(content(&v, "Old.txt", 1), b"old");
        v.delete(&pc(), "Old.txt").unwrap();
        v.recover(&pc(), "Old.txt").unwrap();
        assert!(v.verify().unwrap().problems.is_empty());
    }
}

use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::Barrier;
use std::time::{Duration, SystemTime};

use rusqlite::Connection;
use rusqlite::types::Value;
use tempfile::TempDir;
use vault::{
    Action, Actor, CheckIn, Checksum, Error, FileInfo, Move, Reference, Relocation, State, Update,
    Vault, Version,
};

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

    /// Two versions of a part, an assembly on each, a released file, and one left checked out.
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
        v.add(
            &pc(),
            "Empty.txt",
            io::empty(),
            &card(&[("Material", "none")]),
        )
        .unwrap();
        release(v, &pc(), "Empty.txt").unwrap();
        v.move_to(&pc(), "Empty.txt", "Notes").unwrap();
        relocate(v, &[("Empty.txt", "Blank.txt", "Notes")], &[]).unwrap();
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

fn card(fields: &[(&str, &str)]) -> CheckIn {
    let fields = fields.iter().map(|&(f, v)| (f.to_owned(), v.to_owned()));
    CheckIn {
        card: fields.collect(),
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
            configuration: None,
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

/// Renames and moves, given as name, new name and folder, with new content for what uses them.
fn relocate(
    vault: &Vault,
    moves: &[(&str, &str, &str)],
    updates: &[(&str, u32, &str)],
) -> vault::Result<Vec<FileInfo>> {
    let moves = moves.iter().map(|&(name, new_name, folder)| Move {
        name: name.into(),
        new_name: new_name.into(),
        folder: folder.into(),
    });
    let content: String = updates.iter().map(|&(_, _, content)| content).collect();
    let updates = updates.iter().map(|&(name, version, content)| Update {
        name: name.into(),
        version,
        checksum: Checksum::of(content.as_bytes()).unwrap().0,
        size: content.len() as u64,
    });
    let change = Relocation {
        moves: moves.collect(),
        updates: updates.collect(),
    };
    vault.relocate(&pc(), &change, content.as_bytes())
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
    let health = f.vault.back_up(&backup).unwrap();
    assert_eq!(health.problems.len(), 2, "{health:?}");
    std::fs::remove_dir_all(&backup).unwrap();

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
        "UPDATE revisions SET revision = 9",
        "DELETE FROM revisions",
        "UPDATE card_values SET value = 'x'",
        "DELETE FROM card_values",
        "UPDATE former_names SET name = 'x'",
        "DELETE FROM former_names",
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
fn one_damaged_file_does_not_cost_the_others_in_a_backup() {
    let f = fixture();
    let other = f
        .vault
        .add(&pc(), "b", &b"other"[..], &comment(""))
        .unwrap();
    let version = f.vault.add(&pc(), "a", &b"good"[..], &comment("")).unwrap();
    f.vault.back_up(&f.path("backup")).unwrap();
    fs::write(object(&f.path("backup"), &version), b"bad!").unwrap();
    let health = Vault::restore(&f.path("backup"), &f.path("restored")).unwrap();
    assert_eq!(health.problems.len(), 1, "{health:?}");
    assert!(health.problems[0].contains("backup"), "{health:?}");
    let restored = Vault::open(&f.path("restored")).unwrap();
    restored.read(&other, io::sink()).unwrap();
    // The damage is not copied as if it were the file.
    let read = restored.read(&version, io::sink());
    assert!(matches!(read, Err(Error::Damaged { .. })));
    // Nothing half-made is left lying around either.
    assert_eq!(fs::read_dir(f.dir.path()).unwrap().count(), 3);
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
    assert_eq!(names(v.files().unwrap()), ["Blank.txt"]);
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
            "INSERT INTO files (uid, name, name_key) VALUES ('u', 'Old.txt', 'old.txt'),
                 ('p', 'P.SLDPRT', 'p.sldprt'), ('a', 'A.SLDASM', 'a.sldasm');
             INSERT INTO versions (file_id, number, checksum, size, comment, user, computer)
                 VALUES (1, 1, '{sum}', 3, 'made in v1', 'k', 'PC'),
                     (2, 1, '{sum}', 3, '', 'k', 'PC'), (3, 1, '{sum}', 3, '', 'k', 'PC');
             INSERT INTO version_references VALUES (3, 2, 4);"
        ))
        .unwrap();
    }
    Vault::restore(&f.path("old backup"), &f.path("restored")).unwrap();
    for folder in ["old", "restored"] {
        let v = Vault::open(&f.path(folder)).unwrap();
        assert_eq!(content(&v, "Old.txt", 1), b"old");
        v.delete(&pc(), "Old.txt").unwrap();
        v.recover(&pc(), "Old.txt").unwrap();
        let number = |name| v.file(name).unwrap().part_number;
        assert_eq!(number("Old.txt"), None);
        assert_eq!(number("P.SLDPRT").unwrap(), "P-00001");
        assert_eq!(number("A.SLDASM").unwrap(), "P-00002");
        v.add(&pc(), "New.SLDPRT", &b"new"[..], &comment(""))
            .unwrap();
        assert_eq!(number("New.SLDPRT").unwrap(), "P-00003");
        relocate(&v, &[("P.SLDPRT", "Q.SLDPRT", "")], &[("A.SLDASM", 1, "q")]).unwrap();
        assert_eq!(names(&v, "A.SLDASM", 1), ["A.SLDASM", "P.SLDPRT"]);
        assert_eq!(names(&v, "A.SLDASM", 2), ["A.SLDASM", "Q.SLDPRT"]);
        assert_eq!(v.file("Old.txt").unwrap().state, State::InWork);
        assert!(v.verify().unwrap().problems.is_empty());
    }
}

/// The names under which a version and all it uses are fetched.
fn names(vault: &Vault, name: &str, number: u32) -> Vec<String> {
    let files = vault.with_references(name, Some(number)).unwrap();
    files.into_iter().map(|(name, _)| name).collect()
}

#[test]
fn renaming_updates_what_uses_a_file_and_keeps_its_history() {
    let f = fixture();
    let v = &f.vault;
    let first = CheckIn {
        references: Some(Vec::new()),
        ..card(&[("Material", "Steel")])
    };
    v.add(&pc(), "Part.SLDPRT", &b"part"[..], &first).unwrap();
    let mut sub = uses(&[("Part.SLDPRT", None, 4)]);
    sub.card.insert("Description".into(), "Sub".into());
    v.add(&pc(), "Sub.SLDASM", &b"sub"[..], &sub).unwrap();
    let top = uses(&[("Part.SLDPRT", None, 1), ("Sub.SLDASM", None, 2)]);
    v.add(&pc(), "Top.SLDASM", &b"top"[..], &top).unwrap();
    let outer = uses(&[("Top.SLDASM", None, 1)]);
    v.add(&pc(), "Outer.SLDASM", &b"outer"[..], &outer).unwrap();
    for name in ["Part.SLDPRT", "Sub.SLDASM", "Top.SLDASM"] {
        release(v, &pc(), name).unwrap();
    }
    let uid = v.file("Part.SLDPRT").unwrap().uid;
    let users: Vec<_> = v.users("Part.SLDPRT").unwrap();
    let users: Vec<_> = users.into_iter().map(|user| user.name).collect();
    assert_eq!(users, ["Sub.SLDASM", "Top.SLDASM"]);

    // The part and one of the assemblies that use it get new names in one go.
    let moved = relocate(
        v,
        &[
            ("part.sldprt", "Bærearm.SLDPRT", "Projects"),
            ("Sub.SLDASM", "Frame.SLDASM", ""),
        ],
        &[("Top.SLDASM", 1, "new top"), ("Sub.SLDASM", 1, "new sub")],
    )
    .unwrap();
    assert_eq!(moved[0].name, "Bærearm.SLDPRT");
    assert_eq!(moved[0].uid, uid);
    assert_eq!(moved[0].folder, "Projects");
    assert_eq!(moved[0].former_names, ["Part.SLDPRT"]);
    assert_eq!(moved[0].latest_version, 1);
    assert_eq!(content(v, "Top.SLDASM", 2), b"new top");
    assert_eq!(content(v, "Frame.SLDASM", 2), b"new sub");

    // The new versions belong together, and carry over the card, the state and the release.
    let part = ("Bærearm.SLDPRT".to_owned(), 1, 4);
    assert_eq!(used(v, "Frame.SLDASM", 2), [part]);
    let sub = ("Frame.SLDASM".to_owned(), 2, 2);
    assert!(used(v, "Top.SLDASM", 2).contains(&sub));
    let card = v.card("Frame.SLDASM", None).unwrap();
    assert_eq!(card.fields["Description"], "Sub");
    assert_eq!(card.released.unwrap().revision, 0);
    let top = v.file("Top.SLDASM").unwrap();
    assert_eq!((top.state, top.revision), (State::Released, Some(0)));
    let comment = &v.version("Top.SLDASM", None).unwrap().comment;
    assert!(
        comment.contains("Part.SLDPRT was renamed to Bærearm.SLDPRT"),
        "{comment}"
    );

    // What didn't use the part directly needs no new version, and can still be released.
    assert_eq!(v.file("Outer.SLDASM").unwrap().latest_version, 1);
    release(v, &pc(), "Outer.SLDASM").unwrap();

    // Old versions still come with the names that their content asks for.
    let sorted = |name, number| {
        let mut names = names(v, name, number);
        names.sort();
        names
    };
    assert_eq!(
        sorted("Top.SLDASM", 1),
        ["Part.SLDPRT", "Sub.SLDASM", "Top.SLDASM"]
    );
    assert_eq!(
        sorted("Top.SLDASM", 2),
        ["Bærearm.SLDPRT", "Frame.SLDASM", "Top.SLDASM"]
    );

    // The old name still leads to the file, but only for looking.
    assert_eq!(v.file("PART.sldprt").unwrap().uid, uid);
    assert_eq!(v.history("Part.SLDPRT").unwrap().len(), 1);
    let renamed = |result: vault::Result<_>| matches!(result, Err(Error::Renamed { current, .. }) if current == "Bærearm.SLDPRT");
    assert!(renamed(v.check_out(&pc(), "Part.SLDPRT")));
    assert!(renamed(v.add(&pc(), "Part.SLDPRT", &b"x"[..], &first)));
    let stale = uses(&[("Part.SLDPRT", None, 1)]);
    assert!(renamed(v.add(&pc(), "X.SLDASM", &b"x"[..], &stale)));

    let log = v.log(0).unwrap();
    let was = |action| {
        let entry = log.iter().find(|entry| entry.action == action).unwrap();
        (entry.file_name.as_str(), entry.was.as_deref())
    };
    assert_eq!(was("rename"), ("Bærearm.SLDPRT", Some("Part.SLDPRT")));
    assert_eq!(was("move"), ("Bærearm.SLDPRT", Some("")));

    // It can have its old name back.
    let updates = [("Top.SLDASM", 2, "top 3"), ("Frame.SLDASM", 2, "frame 3")];
    let back = relocate(
        v,
        &[("Bærearm.SLDPRT", "Part.SLDPRT", "Projects")],
        &updates,
    )
    .unwrap();
    assert_eq!(back[0].former_names, ["Bærearm.SLDPRT"]);
    assert!(v.verify().unwrap().problems.is_empty());
}

#[test]
fn a_refused_rename_changes_nothing() {
    let f = fixture();
    let v = &f.vault;
    f.fill();
    v.undo_check_out(&laptop(), "Part.SLDPRT", false).unwrap();
    v.add(&pc(), "Free.SLDPRT", &b"free"[..], &comment(""))
        .unwrap();
    v.add(&pc(), "Gone.SLDPRT", &b"gone"[..], &comment(""))
        .unwrap();
    v.delete(&pc(), "Gone.SLDPRT").unwrap();
    let before = dump(&f.path("vault").join("vault.db"));

    let part = |new_name| [("Part.SLDPRT", new_name, "")];
    let asm = [("Asm.SLDASM", 2, "new")];
    let refused = |moves: &[(&str, &str, &str)], updates: &[(&str, u32, &str)]| {
        let error = relocate(v, moves, updates).unwrap_err();
        assert_eq!(dump(&f.path("vault").join("vault.db")), before, "{error}");
        error
    };
    use Error::*;
    assert!(
        matches!(refused(&part("New.SLDPRT"), &[]), NeedsUpdates { users, .. } if users == ["Asm.SLDASM"])
    );
    assert!(matches!(
        refused(&[("Part.SLDPRT", "Part.SLDPRT", "Elsewhere")], &[]),
        NeedsUpdates { .. }
    ));
    assert!(matches!(
        v.move_to(&pc(), "Part.SLDPRT", "Elsewhere"),
        Err(NeedsUpdates { .. })
    ));
    let stale = [("Asm.SLDASM", 1, "new")];
    assert!(matches!(refused(&part("New.SLDPRT"), &stale), Outdated(_)));
    let needless = [("Asm.SLDASM", 2, "new"), ("Free.SLDPRT", 1, "x")];
    assert!(matches!(
        refused(&part("New.SLDPRT"), &needless),
        Outdated(_)
    ));
    let twice = [asm[0], asm[0]];
    assert!(matches!(
        refused(&part("New.SLDPRT"), &twice),
        ListedTwice(_)
    ));
    assert!(matches!(refused(&part("free.sldprt"), &asm), NameTaken(_)));
    assert!(matches!(refused(&part("Gone.SLDPRT"), &asm), Deleted(_)));
    let blank = [("Free.SLDPRT", "Empty.txt", "")];
    assert!(matches!(refused(&blank, &[]), TypeChanged(_)));
    assert!(matches!(
        refused(&part("a/b.SLDPRT"), &asm),
        InvalidName { .. }
    ));
    let clash = [
        ("Part.SLDPRT", "Same.SLDPRT", ""),
        ("Free.SLDPRT", "same.sldprt", ""),
    ];
    assert!(matches!(refused(&clash, &asm), ListedTwice(_)));

    // Content that arrives damaged, or stops early.
    let change = Relocation {
        moves: vec![Move {
            name: "Part.SLDPRT".into(),
            new_name: "New.SLDPRT".into(),
            folder: String::new(),
        }],
        updates: vec![Update {
            name: "Asm.SLDASM".into(),
            version: 2,
            checksum: Checksum::of(&b"whole"[..]).unwrap().0,
            size: 5,
        }],
    };
    for bad in ["who", "wrong"] {
        assert!(matches!(
            v.relocate(&pc(), &change, bad.as_bytes()),
            Err(ChecksumMismatch { .. })
        ));
    }
    assert_eq!(dump(&f.path("vault").join("vault.db")), before);

    // Neither the file nor what uses it may be checked out, by anyone.
    for name in ["Part.SLDPRT", "Asm.SLDASM"] {
        v.check_out(&pc(), name).unwrap();
        assert!(matches!(
            relocate(v, &part("New.SLDPRT"), &asm),
            Err(CheckedOut { .. })
        ));
        v.undo_check_out(&pc(), name, false).unwrap();
    }

    // A change of case needs no updates, because Windows sees the same name.
    relocate(v, &part("PART.SLDPRT"), &[]).unwrap();
    assert_eq!(v.file("Part.SLDPRT").unwrap().name, "PART.SLDPRT");
    assert!(v.file("Part.SLDPRT").unwrap().former_names.is_empty());

    // A former name stays reserved.
    relocate(v, &[("Free.SLDPRT", "Taken.SLDPRT", "")], &[]).unwrap();
    assert!(matches!(
        relocate(v, &part("Free.SLDPRT"), &asm),
        Err(Renamed { .. })
    ));
}

#[test]
fn deleted_assemblies_are_updated_too() {
    let f = fixture();
    let v = &f.vault;
    v.add(&pc(), "P.SLDPRT", &b"p"[..], &comment("")).unwrap();
    let asm = uses(&[("P.SLDPRT", None, 1)]);
    v.add(&pc(), "A.SLDASM", &b"a"[..], &asm).unwrap();
    v.delete(&pc(), "A.SLDASM").unwrap();
    let moves = [("P.SLDPRT", "Q.SLDPRT", "")];
    assert!(matches!(
        relocate(v, &moves, &[]),
        Err(Error::NeedsUpdates { .. })
    ));
    relocate(v, &moves, &[("A.SLDASM", 1, "b")]).unwrap();
    assert!(v.file("A.SLDASM").unwrap().deleted);
    v.recover(&pc(), "A.SLDASM").unwrap();
    assert_eq!(names(v, "A.SLDASM", 2), ["A.SLDASM", "Q.SLDPRT"]);
}

/// Checks or finishes a file, with what that asks for.
fn sign(
    vault: &Vault,
    actor: &Actor,
    name: &str,
    step: &str,
    key: &'static str,
) -> vault::Result<FileInfo> {
    let values = [
        (format!("{step} By"), "ab".to_owned()),
        (format!("{step} Date"), "2026-01-02".to_owned()),
    ];
    let said = vault::Said {
        comment: None,
        values: values.into(),
    };
    vault.transition(actor, name, vault::Which::Key(key), &said)
}

/// Releases a file that is in work, which takes checking and approving first.
fn release(vault: &Vault, actor: &Actor, name: &str) -> vault::Result<FileInfo> {
    sign(vault, actor, name, "Checked", "check")?;
    sign(vault, actor, name, "Approved", "approve")?;
    vault.change_state(actor, name, Action::Release)
}

/// Takes a new file to a state, using only allowed moves.
fn file_in(vault: &Vault, name: &str, state: State) {
    vault
        .add(&pc(), name, name.as_bytes(), &comment(""))
        .unwrap();
    if state != State::InWork {
        release(vault, &pc(), name).unwrap();
    }
    let moves: &[Action] = match state {
        State::InWork | State::Released => &[],
        State::MinorEdit => &[Action::MinorEdit],
        State::Obsolete => &[Action::Retire],
    };
    for &action in moves {
        vault.change_state(&pc(), name, action).unwrap();
    }
    assert_eq!(vault.file(name).unwrap().state, state);
}

/// Every action in every state, against the chart in the spec written out by hand.
#[test]
fn only_the_charted_moves_are_possible() {
    let f = fixture();
    let v = &f.vault;
    for state in State::ALL {
        for action in Action::ALL {
            let name = format!("{state} {action}");
            file_in(v, &name, state);
            let before = (v.file(&name).unwrap(), v.revisions(&name).unwrap());
            let expected = match (state, action) {
                (State::Released, Action::NewRevision) => Some((State::InWork, 0)),
                (State::Released, Action::MinorEdit) => Some((State::MinorEdit, 0)),
                (State::Released, Action::Retire) => Some((State::Obsolete, 0)),
                (State::MinorEdit, Action::FinishMinorEdit) => Some((State::Released, 0)),
                (State::Obsolete, Action::Reinstate) => Some((State::Released, 0)),
                _ => None,
            };
            let result = if (state, action) == (State::MinorEdit, Action::FinishMinorEdit) {
                sign(v, &pc(), &name, "Checked", "finish-minor-edit")
            } else {
                v.change_state(&pc(), &name, action)
            };
            match (expected, result) {
                (Some((to, revision)), Ok(file)) => {
                    assert_eq!((file.state, file.revision), (to, Some(revision)), "{name}");
                }
                (None, Err(e)) => {
                    // From In Work a release has to be told what comes first.
                    let first = (state, action) == (State::InWork, Action::Release);
                    match e {
                        Error::Conflict(why) if first => {
                            assert!(why.contains("checked and approved first"), "{why}");
                        }
                        Error::NotAllowed { .. } if !first => {}
                        e => panic!("{name}: {e}"),
                    }
                    let after = (v.file(&name).unwrap(), v.revisions(&name).unwrap());
                    assert_eq!(after, before, "{name}");
                }
                (_, result) => panic!("{name}: {result:?}"),
            }
        }
        let name = format!("{state} check out");
        file_in(v, &name, state);
        match v.check_out(&pc(), &name) {
            Ok(_) => assert!(matches!(state, State::InWork | State::MinorEdit)),
            Err(Error::NotEditable { .. }) => {
                assert!(matches!(state, State::Released | State::Obsolete));
            }
            Err(e) => panic!("{name}: {e}"),
        }
    }
}

/// Build step 3 in the spec is done when this passes.
#[test]
fn release_minor_edit_and_new_revision_number_correctly() {
    let f = fixture();
    let v = &f.vault;
    let act = |action| v.change_state(&pc(), "P.SLDPRT", action);
    let release = || release(v, &pc(), "P.SLDPRT").unwrap().revision;
    let finish = || sign(v, &pc(), "P.SLDPRT", "Checked", "finish-minor-edit").unwrap();
    let edit = |content: &[u8]| {
        v.check_out(&pc(), "P.SLDPRT").unwrap();
        // Nothing moves while the file is out, or the release would miss the edit.
        for action in Action::ALL {
            assert!(matches!(act(action), Err(Error::CheckedOut { .. })));
        }
        v.check_in(&pc(), "P.SLDPRT", content, &comment(""))
            .unwrap();
    };
    v.add(&pc(), "P.SLDPRT", &b"1"[..], &comment("")).unwrap();
    edit(b"2");
    assert_eq!(release(), Some(0));
    act(Action::MinorEdit).unwrap();
    edit(b"3");
    assert_eq!(finish().revision, Some(0));
    act(Action::NewRevision).unwrap();
    edit(b"4");
    assert_eq!(release(), Some(1));
    act(Action::Retire).unwrap();
    assert_eq!(act(Action::Reinstate).unwrap().revision, Some(1));

    let revisions = v.revisions("P.SLDPRT").unwrap();
    let summary: Vec<_> = revisions.iter().map(|r| (r.revision, r.version)).collect();
    assert_eq!(summary, [(1, 4), (0, 3), (0, 2)]);
    assert!(matches!(
        v.delete(&pc(), "P.SLDPRT"),
        Err(Error::EverReleased(_))
    ));

    let released = v.card("P.SLDPRT", Some(3)).unwrap().released.unwrap();
    assert_eq!((released.revision, released.user.as_str()), (0, "k"));
    assert!(released.at.starts_with("20"));
    assert_eq!(v.card("P.SLDPRT", Some(1)).unwrap().released, None);
}

#[test]
fn an_assembly_is_only_released_on_released_parts() {
    let f = fixture();
    let v = &f.vault;
    let act = |name, action| v.change_state(&pc(), name, action);
    let release = |name| release(v, &pc(), name);
    let approve = || {
        sign(v, &pc(), "A.SLDASM", "Checked", "check").unwrap();
        sign(v, &pc(), "A.SLDASM", "Approved", "approve").unwrap();
    };
    let refused = |reason: &str| match act("A.SLDASM", Action::Release) {
        Err(Error::NotReady { problems, .. }) => {
            assert!(problems.iter().any(|p| p.contains(reason)), "{problems:?}");
            problems.len()
        }
        other => panic!("{other:?}"),
    };
    v.add(&pc(), "P.SLDPRT", &b"p1"[..], &comment("")).unwrap();
    v.add(&pc(), "Q.SLDPRT", &b"q1"[..], &comment("")).unwrap();
    let parts = uses(&[("P.SLDPRT", None, 1), ("Q.SLDPRT", None, 1)]);
    v.add(&pc(), "A.SLDASM", &b"a"[..], &parts).unwrap();

    approve();
    assert_eq!(refused("P.SLDPRT is In Work"), 2);
    release("Q.SLDPRT").unwrap();
    assert_eq!(refused("P.SLDPRT is In Work"), 1);
    // Releasing a newer version than the one the assembly was built from isn't enough.
    v.check_out(&pc(), "P.SLDPRT").unwrap();
    v.check_in(&pc(), "P.SLDPRT", &b"p2"[..], &comment(""))
        .unwrap();
    release("P.SLDPRT").unwrap();
    assert_eq!(
        refused("version 1 of P.SLDPRT, which was never released"),
        1
    );
    // Nothing moved. It has to be sent back to be changed.
    assert_eq!(v.file("A.SLDASM").unwrap().state_key, "approved");
    let back = vault::Said {
        comment: Some("rebuilt".into()),
        ..Default::default()
    };
    v.transition(&pc(), "A.SLDASM", vault::Which::Key("approve-back"), &back)
        .unwrap();

    v.check_out(&pc(), "A.SLDASM").unwrap();
    v.check_in(&pc(), "A.SLDASM", &b"a"[..], &parts).unwrap();
    act("P.SLDPRT", Action::MinorEdit).unwrap();
    approve();
    refused("P.SLDPRT is Minor Edit");
    sign(v, &pc(), "P.SLDPRT", "Checked", "finish-minor-edit").unwrap();
    assert_eq!(act("A.SLDASM", Action::Release).unwrap().revision, Some(0));
}

#[test]
fn data_cards_stay_with_their_version() {
    let f = fixture();
    let v = &f.vault;
    let first = card(&[("Description", " Bracket Ø10 "), ("material", "Steel")]);
    v.add(&pc(), "P.SLDPRT", &b"1"[..], &first).unwrap();
    v.check_out(&pc(), "P.SLDPRT").unwrap();
    for (field, value) in [
        ("Part Number", "X"),
        ("revision", "7"),
        ("Checked By", "me"),
    ] {
        let result = v.check_in(&pc(), "P.SLDPRT", &b"2"[..], &card(&[(field, value)]));
        assert!(matches!(result, Err(Error::VaultField(_))), "{field}");
    }
    let typo = v.check_in(&pc(), "P.SLDPRT", &b"2"[..], &card(&[("Materiel", "x")]));
    assert!(matches!(typo, Err(Error::NoSuchField(_))));
    let second = card(&[("Material", ""), ("Drawn By", "k")]);
    v.check_in(&pc(), "P.SLDPRT", &b"2"[..], &second).unwrap();

    let fields = |name, number| {
        let fields = v.card(name, number).unwrap().fields;
        fields
            .into_iter()
            .map(|(f, v)| format!("{f}={v}"))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        fields("P.SLDPRT", Some(1)),
        ["Description=Bracket Ø10", "Material=Steel"]
    );
    assert_eq!(
        fields("P.SLDPRT", None),
        ["Description=Bracket Ø10", "Drawn By=k"]
    );

    // A drawing shows the part version it was made from, except where it has its own value.
    let drawing = CheckIn {
        references: uses(&[("P.SLDPRT", Some(1), 1)]).references,
        ..card(&[("Description", "Machining")])
    };
    v.add(&pc(), "P.SLDDRW", &b"d"[..], &drawing).unwrap();
    assert_eq!(
        fields("P.SLDDRW", None),
        ["Description=Machining", "Material=Steel"]
    );
    assert_eq!(
        v.card("P.SLDDRW", None).unwrap().part_number.unwrap(),
        "P-00001"
    );
    assert_eq!(v.file("P.SLDDRW").unwrap().part_number, None);
}

#[test]
fn part_numbers_are_never_used_twice() {
    let f = fixture();
    let root = f.path("vault");
    std::thread::scope(|scope| {
        for i in 0..4 {
            let root = &root;
            scope.spawn(move || {
                let vault = Vault::open(root).unwrap();
                for j in 0..5 {
                    let name = format!("{i}-{j}.SLDPRT");
                    vault
                        .add(&pc(), &name, name.as_bytes(), &comment(""))
                        .unwrap();
                }
            });
        }
    });
    let numbers = || {
        let files = f.vault.files().unwrap().into_iter();
        let mut numbers: Vec<_> = files.filter_map(|file| file.part_number).collect();
        numbers.sort();
        numbers
    };
    let expected: Vec<_> = (1..=20).map(|n| format!("P-{n:05}")).collect();
    assert_eq!(numbers(), expected);
    // Not even the number of a deleted part comes free.
    let last = f.vault.files().unwrap().into_iter();
    let last = last
        .max_by_key(|file| file.part_number.clone())
        .unwrap()
        .name;
    f.vault.delete(&pc(), &last).unwrap();
    f.vault
        .add(&pc(), "New.sldasm", &b"n"[..], &comment(""))
        .unwrap();
    assert_eq!(numbers().last().unwrap(), "P-00021");
}

/// Windows can't have a file and a folder with one name in one place.
#[test]
fn a_file_and_a_folder_never_get_the_same_place() {
    let f = fixture();
    let v = &f.vault;
    let place = |name: &str, new_name: &str, folder: &str| Relocation {
        moves: vec![Move {
            name: name.into(),
            new_name: new_name.into(),
            folder: folder.into(),
        }],
        updates: vec![],
    };
    let relocate = |change: Relocation| v.relocate(&pc(), &change, io::empty());
    let clash = |result: Result<(), Error>| match result {
        Err(Error::Conflict(said)) => assert!(said.contains("same name"), "{said}"),
        other => panic!("{other:?}"),
    };
    for name in ["Top", "Part"] {
        v.add(&pc(), name, name.as_bytes(), &comment("")).unwrap();
    }
    v.move_to(&pc(), "Part", "A").unwrap();
    v.make_folder("Free/Taken").unwrap();

    // A folder where a file is, itself or on the way.
    clash(v.make_folder("top").map(drop));
    clash(v.make_folder("A/PART/Deeper").map(drop));
    clash(v.move_to(&pc(), "Top", "A/Part").map(drop));
    clash(relocate(place("Top", "Top", "a/part/x")).map(drop));
    clash(
        v.add_dropped(&pc(), "New", "Top/x", &b"n"[..], None)
            .map(drop),
    );
    // Its own old place is free, but not the new one inside itself.
    relocate(place("Part", "Part", "A/Part")).unwrap();
    clash(relocate(place("Part", "a", "")).map(drop));
    relocate(place("Part", "X", "Y/X")).unwrap();
    clash(relocate(place("X", "X", "Y")).map(drop));
    clash(relocate(place("X", "Part", "A")).map(drop));
    relocate(place("X", "Part", "B")).unwrap();

    // A file where a folder is.
    clash(v.add(&pc(), "free", &b"n"[..], &comment("")).map(drop));
    clash(
        v.add_dropped(&pc(), "taken", "Free", &b"n"[..], None)
            .map(drop),
    );
    clash(relocate(place("Top", "Taken", "Free")).map(drop));
    clash(relocate(place("Top", "FREE", "")).map(drop));
    relocate(place("Top", "Taken", "")).unwrap();
    clash(v.move_to(&pc(), "Taken", "Free").map(drop));

    // Within one request.
    let mut two = place("Taken", "Q", "");
    two.moves.extend(place("Part", "Part", "Q").moves);
    clash(relocate(two).map(drop));

    // A deleted file is in nobody's way, but can't come back while the folder is there.
    v.delete(&pc(), "Taken").unwrap();
    v.make_folder("Taken").unwrap();
    clash(v.recover(&pc(), "Taken"));
    v.remove_folder("Taken").unwrap();
    v.recover(&pc(), "Taken").unwrap();
    assert!(v.verify().unwrap().problems.is_empty());
}

/// It could be made before, so there may be vaults with one.
#[test]
fn a_file_and_a_folder_in_the_same_place_stay_usable() {
    let f = fixture();
    f.vault.add(&pc(), "Both", &b"1"[..], &comment("")).unwrap();
    let db = Connection::open(f.path("vault").join("vault.db")).unwrap();
    db.execute(
        "INSERT INTO folders (name_key, path) VALUES ('both', 'Both')",
        [],
    )
    .unwrap();
    let v = Vault::open(&f.path("vault")).unwrap();
    v.make_folder("both").unwrap();
    v.make_folder("Both/Inside").unwrap();
    v.add_dropped(&pc(), "New", "Both", &b"n"[..], None)
        .unwrap();
    v.check_out(&pc(), "Both").unwrap();
    v.check_in(&pc(), "Both", &b"2"[..], &comment("")).unwrap();
    assert_eq!(v.move_to(&pc(), "Both", "").unwrap(), "");
    let change = Relocation {
        moves: vec![Move {
            name: "Both".into(),
            new_name: "BOTH".into(),
            folder: String::new(),
        }],
        updates: vec![],
    };
    v.relocate(&pc(), &change, io::empty()).unwrap();
    v.move_to(&pc(), "BOTH", "Elsewhere").unwrap();
    assert!(v.verify().unwrap().problems.is_empty());
}

#[test]
fn folders_are_only_for_browsing() {
    let f = fixture();
    let v = &f.vault;
    for name in ["a", "b", "c"] {
        v.add(&pc(), name, name.as_bytes(), &comment("")).unwrap();
    }
    assert_eq!(
        v.move_to(&pc(), "a", "/Projects//Bracket/").unwrap(),
        "Projects/Bracket"
    );
    assert_eq!(
        v.move_to(&pc(), "b", r"projects\Frame").unwrap(),
        "Projects/Frame"
    );
    assert_eq!(
        v.move_to(&pc(), "b", r"Hardware\Bolts & Screws").unwrap(),
        "Hardware/Bolts & Screws"
    );
    v.move_to(&pc(), "b", "Projects/Frame").unwrap();
    release(v, &pc(), "c").unwrap();
    assert_eq!(
        v.move_to(&pc(), "c", "PROJECTS/bracket").unwrap(),
        "Projects/Bracket"
    );
    for bad in ["../x", "a/CON", "a:b"] {
        assert!(matches!(
            v.move_to(&pc(), "a", bad),
            Err(Error::InvalidName { .. })
        ));
    }
    // A name is still unique across the whole vault.
    assert!(matches!(
        v.add(&pc(), "A", &b"x"[..], &comment("")),
        Err(Error::NameTaken(_))
    ));
    assert_eq!(v.move_to(&pc(), "a", "").unwrap(), "");
    assert_eq!(v.file("a").unwrap().folder, "");
}

#[test]
fn search_covers_names_numbers_folders_and_the_latest_card() {
    let f = fixture();
    let v = &f.vault;
    v.add(
        &pc(),
        "Bærearm.SLDPRT",
        &b"1"[..],
        &card(&[("Material", "Stål S355")]),
    )
    .unwrap();
    v.add(
        &pc(),
        "Plate.SLDPRT",
        &b"2"[..],
        &card(&[("Material", "Brass")]),
    )
    .unwrap();
    v.move_to(&pc(), "Plate.SLDPRT", "Projects/Frame").unwrap();
    v.check_out(&pc(), "Plate.SLDPRT").unwrap();
    v.check_in(
        &pc(),
        "Plate.SLDPRT",
        &b"3"[..],
        &card(&[("Material", "Copper")]),
    )
    .unwrap();
    let found = |text| {
        let files = v.search(text).unwrap().into_iter();
        files.map(|file| file.name).collect::<Vec<_>>()
    };
    for text in ["BÆREARM", "stål", "s355 bære", "P-00001"] {
        assert_eq!(found(text), ["Bærearm.SLDPRT"], "{text}");
    }
    for text in ["copper", "frame plate", "p-00002"] {
        assert_eq!(found(text), ["Plate.SLDPRT"], "{text}");
    }
    assert_eq!(found("sldprt").len(), 2);
    for text in ["brass", "stål copper", "%"] {
        assert!(found(text).is_empty(), "{text}");
    }
    v.undo_check_out(&pc(), "Plate.SLDPRT", true).unwrap_err();
    v.delete(&pc(), "Plate.SLDPRT").unwrap();
    assert!(found("copper").is_empty());
}

#[test]
fn old_temporary_files_are_removed_and_nothing_else_is() {
    let f = fixture();
    let version = f
        .vault
        .add(&pc(), "Part.SLDPRT", &b"part"[..], &comment("first"))
        .unwrap();
    let incoming = f.path("vault").join("incoming");
    let day = Duration::from_secs(24 * 60 * 60);
    let age = |path: &Path, days: u32| {
        let file = fs::File::options().write(true).open(path).unwrap();
        file.set_modified(SystemTime::now() - day * days).unwrap();
    };
    for name in ["old", "new"] {
        fs::write(incoming.join(name), "cut off").unwrap();
    }
    fs::create_dir(incoming.join("folder")).unwrap();
    fs::write(incoming.join("folder").join("inside"), "not ours").unwrap();
    age(&incoming.join("old"), 2);
    age(&incoming.join("folder").join("inside"), 2);

    assert_eq!(f.vault.clean_incoming(day).unwrap(), 1);
    assert!(!incoming.join("old").exists());
    assert!(incoming.join("new").exists());
    assert!(incoming.join("folder").join("inside").exists());
    assert!(f.object(&version).exists());
}

/// Made as the test runs, so that no password is ever written down.
fn a_password() -> String {
    uuid::Uuid::new_v4().to_string()
}

fn refused_sign_in(vault: &Vault, username: &str, password: &str) {
    let answer = vault.sign_in(username, password, "PC", true);
    assert!(matches!(answer, Err(Error::SignInRefused)));
}

fn works(vault: &Vault, key: &str) -> bool {
    vault.authenticate(key).unwrap().is_some()
}

#[test]
fn a_vault_from_before_passwords_keeps_its_keys_and_takes_one() {
    let f = fixture();
    let root = f.path("old");
    fs::create_dir_all(root.join("objects")).unwrap();
    fs::create_dir(root.join("incoming")).unwrap();
    let db = Connection::open(root.join("vault.db")).unwrap();
    for migration in [
        include_str!("../src/schema_1.sql"),
        include_str!("../src/schema_2.sql"),
        include_str!("../src/schema_3.sql"),
        include_str!("../src/schema_4.sql"),
        include_str!("../src/schema_5.sql"),
    ] {
        db.execute_batch(migration).unwrap();
    }
    db.pragma_update(None, "application_id", 0x5044_4D4C)
        .unwrap();
    db.pragma_update(None, "user_version", 5).unwrap();
    let key = "pdm_from_before";
    let hash = Checksum::of(key.as_bytes()).unwrap().0.to_string();
    db.execute(
        "INSERT INTO keys (key_hash, user, computer, can_write) VALUES (?1, 'k', 'PC', 1)",
        [hash],
    )
    .unwrap();
    drop(db);

    let v = Vault::open(&root).unwrap();
    assert!(works(&v, key));
    assert!(!v.keys().unwrap()[0].signed_in);
    let password = a_password();
    refused_sign_in(&v, "k", &password);
    v.set_password("k", &password).unwrap();
    v.sign_in("k", &password, "LAPTOP", true).unwrap();
    assert!(works(&v, key));
}

#[test]
fn only_the_right_username_and_password_sign_in() {
    let f = fixture();
    let v = &f.vault;
    let password = a_password();
    assert!(matches!(
        v.set_password(" k", &password),
        Err(Error::BadUsername)
    ));
    assert!(matches!(
        v.set_password("k", &password[..7]),
        Err(Error::BadPassword)
    ));
    v.set_password("Owner", &password).unwrap();
    refused_sign_in(v, "Owner", &a_password());
    refused_sign_in(v, "someone", &password);
    refused_sign_in(v, "Owner", "");
    assert!(v.keys().unwrap().is_empty());

    // The case of the username doesn't matter, and the key gets it as it was set.
    let signed = v.sign_in("owner", &password, "PC", true).unwrap();
    let found = v.authenticate(&signed.key).unwrap().unwrap();
    assert_eq!(
        (found.actor.user.as_str(), found.actor.computer.as_str()),
        ("Owner", "PC")
    );
    assert!(found.can_write && found.signed_in);
    let reader = v.sign_in("Owner", &password, "web-1", false).unwrap();
    assert!(!v.authenticate(&reader.key).unwrap().unwrap().can_write);

    // Only the hash is stored, and each has a salt of its own.
    let db = Connection::open(f.path("vault").join("vault.db")).unwrap();
    let stored = || -> String {
        db.query_row("SELECT password_hash FROM users", [], |row| row.get(0))
            .unwrap()
    };
    let first = stored();
    assert!(first.starts_with("$argon2id$") && !first.contains(&password));
    v.set_password("Owner", &password).unwrap();
    assert_ne!(stored(), first);
}

#[test]
fn signing_in_replaces_only_what_signing_in_made() {
    let f = fixture();
    let v = &f.vault;
    let password = a_password();
    v.set_password("k", &password).unwrap();
    let sign_in = |computer| v.sign_in("k", &password, computer, true);

    let by_hand = v.add_key(&pc(), true).unwrap();
    assert!(matches!(sign_in("PC"), Err(Error::HandMadeKey(computer)) if computer == "PC"));
    assert!(works(v, &by_hand));
    assert!(!v.sign_out(&by_hand).unwrap());
    assert!(works(v, &by_hand));

    let first = sign_in("LAPTOP").unwrap().key;
    assert!(works(v, &first));
    // The old key keeps working until the new one has been seen.
    let second = sign_in("LAPTOP").unwrap().key;
    assert!(works(v, &first));
    let third = sign_in("LAPTOP").unwrap().key;
    assert!(works(v, &first) && !works(v, &second));
    assert!(works(v, &third));
    assert!(!works(v, &first) && works(v, &third));
    assert!(matches!(
        v.add_key(&laptop(), true),
        Err(Error::KeyExists(_))
    ));

    assert!(v.sign_out(&third).unwrap());
    assert!(!works(v, &third));

    // A new password ends every sign-in, and nothing else.
    let again = sign_in("LAPTOP").unwrap().key;
    v.set_password("k", &a_password()).unwrap();
    assert!(!works(v, &again));
    assert!(works(v, &by_hand));
    refused_sign_in(v, "k", &password);
}

#[test]
fn a_check_out_stays_with_its_computer_under_a_new_username() {
    let f = fixture();
    let v = &f.vault;
    v.add(&pc(), "P.SLDPRT", &b"one"[..], &comment("")).unwrap();
    v.check_out(&pc(), "P.SLDPRT").unwrap();
    let password = a_password();
    v.set_password("Owner", &password).unwrap();
    let key = v.sign_in("Owner", &password, "PC", true).unwrap().key;
    let actor = v.authenticate(&key).unwrap().unwrap().actor;
    assert_ne!(actor.user, pc().user);
    let version = v
        .check_in(&actor, "P.SLDPRT", &b"two"[..], &comment(""))
        .unwrap();
    assert_eq!(version.user, "Owner");
}

#[test]
fn a_backup_keeps_the_account() {
    let f = fixture();
    let password = a_password();
    f.vault.set_password("k", &password).unwrap();
    let key = f.vault.sign_in("k", &password, "PC", true).unwrap().key;
    f.vault.back_up(&f.path("backup")).unwrap();
    Vault::restore(&f.path("backup"), &f.path("restored")).unwrap();
    let v = Vault::open(&f.path("restored")).unwrap();
    assert!(works(&v, &key));
    v.sign_in("k", &password, "LAPTOP", true).unwrap();
}

/// Why the restore guide says to set a new password and look through the keys.
#[test]
fn a_restore_brings_back_old_ways_in_until_they_are_ended() {
    let f = fixture();
    let (old, new) = (a_password(), a_password());
    f.vault.set_password("k", &old).unwrap();
    let signed = f.vault.sign_in("k", &old, "LAPTOP", true).unwrap().key;
    let by_hand = f.vault.add_key(&pc(), true).unwrap();
    f.vault.back_up(&f.path("backup")).unwrap();
    f.vault.set_password("k", &new).unwrap();
    f.vault.revoke_key("PC").unwrap();

    Vault::restore(&f.path("backup"), &f.path("restored")).unwrap();
    let v = Vault::open(&f.path("restored")).unwrap();
    assert!(works(&v, &signed) && works(&v, &by_hand));
    v.set_password("k", &new).unwrap();
    refused_sign_in(&v, "k", &old);
    assert!(!works(&v, &signed));
    // Keys made by hand have to be revoked by hand.
    assert!(works(&v, &by_hand));
    v.revoke_key("PC").unwrap();
    assert!(!works(&v, &by_hand));
}

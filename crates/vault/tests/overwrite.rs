//! A check-in that replaces the latest version instead of adding another.

use std::fs;
use std::io::{self, Read};
use std::path::PathBuf;
use std::time::Duration;

use rusqlite::Connection;
use tempfile::TempDir;
use vault::{
    Actor, CheckIn, Checksum, Error, Reference, Relocation, Said, Update, Vault, Version, Which,
};

struct Fixture {
    dir: TempDir,
    v: Vault,
}

fn fixture() -> Fixture {
    let dir = TempDir::new().unwrap();
    let v = Vault::create(&dir.path().join("vault")).unwrap();
    Fixture { dir, v }
}

impl Fixture {
    fn object(&self, content: &str) -> PathBuf {
        let sum = sum(content).to_string();
        let objects = self.dir.path().join("vault/objects");
        objects.join(&sum[..2]).join(sum)
    }

    fn left_in_incoming(&self) -> usize {
        let incoming = self.dir.path().join("vault/incoming");
        fs::read_dir(incoming).unwrap().count()
    }

    fn sql(&self) -> Connection {
        Connection::open(self.dir.path().join("vault/vault.db")).unwrap()
    }
}

fn on(user: &str, computer: &str) -> Actor {
    Actor {
        user: user.into(),
        computer: computer.into(),
    }
}

fn pc() -> Actor {
    on("k", "PC")
}

fn sum(content: &str) -> Checksum {
    Checksum::of(content.as_bytes()).unwrap().0
}

fn with(comment: &str, card: &[(&str, &str)], uses: &[&str]) -> CheckIn {
    let uses = uses.iter().map(|name| Reference {
        name: name.to_string(),
        version: None,
        quantity: 1,
        configuration: None,
    });
    let card = card.iter().map(|(k, v)| (k.to_string(), v.to_string()));
    CheckIn {
        comment: comment.into(),
        card: card.collect(),
        references: Some(uses.collect()),
        ..CheckIn::default()
    }
}

fn add(v: &Vault, name: &str, content: &str, uses: &[&str]) {
    let details = with("first", &[], uses);
    v.add(&pc(), name, content.as_bytes(), &details).unwrap();
}

/// Checks the file out and replaces its latest version.
fn replace(v: &Vault, name: &str, content: &str, uses: &[&str]) -> vault::Result<Version> {
    v.check_out(&pc(), name).unwrap();
    let number = v.file(name).unwrap().latest_version;
    let details = with("again", &[], uses);
    let done = v.overwrite(&pc(), name, number, content.as_bytes(), &details);
    if done.is_err() {
        v.undo_check_out(&pc(), name, false).unwrap();
    }
    done
}

fn read(v: &Vault, name: &str, number: u32) -> String {
    let mut bytes = Vec::new();
    v.read(&v.version(name, Some(number)).unwrap(), &mut bytes)
        .unwrap();
    String::from_utf8(bytes).unwrap()
}

fn go(v: &Vault, name: &str, key: &'static str, step: &str) {
    let mut said = Said {
        comment: Some("because".into()),
        ..Said::default()
    };
    if !step.is_empty() {
        said.values.insert(format!("{step} By"), "ab".into());
        said.values
            .insert(format!("{step} Date"), "2026-01-02".into());
    }
    v.transition(&pc(), name, Which::Key(key), &said).unwrap();
}

fn release(v: &Vault, name: &str) {
    go(v, name, "check", "Checked");
    go(v, name, "approve", "Approved");
    go(v, name, "release", "");
}

/// Refused with a reason that has these words, both when asked beforehand and when tried, and
/// nothing changed.
fn refused(f: &Fixture, name: &str, words: &str) {
    let v = &f.v;
    let before = v.history(name).unwrap();
    let (number, reason) = v.overwritable(name).unwrap();
    assert_eq!(number, before[0].number);
    let reason = reason.unwrap();
    assert!(reason.contains(words), "{reason}");
    if v.check_out(&pc(), name).is_ok() {
        let uses = v.references(name, None).unwrap();
        let uses: Vec<_> = uses.iter().map(|u| u.name.as_str()).collect();
        let details = with("", &[], &uses);
        let error = v.overwrite(&pc(), name, number, &b"other"[..], &details);
        let error = error.unwrap_err();
        assert!(matches!(error, Error::Conflict(_)), "{error}");
        assert!(error.to_string().contains(&reason), "{error}");
        assert!(v.file(name).unwrap().checkout.is_some());
        v.undo_check_out(&pc(), name, false).unwrap();
    }
    assert_eq!(v.history(name).unwrap(), before);
    // Refused before anything was copied.
    assert!(!f.object("other").exists());
}

#[test]
fn the_latest_version_is_replaced_and_keeps_its_number() {
    let f = fixture();
    let v = &f.v;
    add(v, "A.SLDPRT", "a", &[]);
    add(v, "B.SLDPRT", "b", &[]);
    v.add(
        &pc(),
        "Asm.SLDASM",
        &b"one"[..],
        &with(
            "first",
            &[("Description", "Old"), ("Material", "Steel")],
            &["A.SLDPRT"],
        ),
    )
    .unwrap();
    let old = v.version("Asm.SLDASM", None).unwrap();

    v.check_out(&pc(), "Asm.SLDASM").unwrap();
    let details = with("second", &[("Description", "New")], &["B.SLDPRT"]);
    let new = v
        .overwrite(&pc(), "Asm.SLDASM", 1, &b"two"[..], &details)
        .unwrap();

    assert_eq!((new.number, new.comment.as_str()), (1, "second"));
    assert_eq!(v.history("Asm.SLDASM").unwrap(), std::slice::from_ref(&new));
    assert_eq!(read(v, "Asm.SLDASM", 1), "two");
    let was = &new.overwritten[..];
    assert_eq!(was.len(), 1);
    assert_eq!(
        (was[0].checksum, was[0].comment.as_str(), &was[0].at),
        (old.checksum, "first", &old.at)
    );
    assert!(new.used_to_hold(&sum("one")) && !new.used_to_hold(&sum("two")));

    let file = v.file("Asm.SLDASM").unwrap();
    assert_eq!((file.latest_version, file.checkout), (1, None));
    assert_eq!(file.latest_checksum, Some(sum("two")));
    let card = v.card("Asm.SLDASM", None).unwrap().fields;
    assert_eq!(
        (&*card["Description"], &*card["Material"]),
        ("New", "Steel")
    );
    let used = v.references("Asm.SLDASM", None).unwrap();
    assert_eq!(used.len(), 1);
    assert_eq!(used[0].name, "B.SLDPRT");
    // Nothing uses the first one any more.
    assert_eq!(v.overwritable("A.SLDPRT").unwrap(), (1, None));

    let log = v.log(0).unwrap();
    let last = log.last().unwrap();
    assert_eq!((last.action.as_str(), last.version), ("overwrite", Some(1)));

    // And once more, by someone else, after which an ordinary check-in goes on from there.
    let other = on("m", "LAPTOP");
    v.check_out(&other, "Asm.SLDASM").unwrap();
    let details = with("third", &[], &["B.SLDPRT"]);
    let third = v
        .overwrite(&other, "Asm.SLDASM", 1, &b"three"[..], &details)
        .unwrap();
    let sums: Vec<_> = third.overwritten.iter().map(|o| o.checksum).collect();
    assert_eq!(sums, [sum("two"), sum("one")]);
    assert_eq!(
        (third.user.as_str(), third.overwritten[0].user.as_str()),
        ("m", "k")
    );
    v.check_out(&pc(), "Asm.SLDASM").unwrap();
    let next = v
        .check_in(&pc(), "Asm.SLDASM", &b"four"[..], &details)
        .unwrap();
    assert_eq!((next.number, next.overwritten.len()), (2, 0));
    assert_eq!(read(v, "Asm.SLDASM", 1), "three");
    assert!(v.verify().unwrap().problems.is_empty());
}

#[test]
fn only_whoever_has_it_checked_out_may_replace_the_latest() {
    let f = fixture();
    let v = &f.v;
    add(v, "P.SLDPRT", "one", &[]);
    let try_it = |actor: &Actor, number| {
        v.overwrite(
            actor,
            "P.SLDPRT",
            number,
            &b"other"[..],
            &with("", &[], &[]),
        )
        .unwrap_err()
    };
    assert!(matches!(try_it(&pc(), 1), Error::NotCheckedOut(_)));
    v.check_out(&pc(), "P.SLDPRT").unwrap();
    let laptop = on("k", "LAPTOP");
    assert!(matches!(try_it(&laptop, 1), Error::CheckedOut { .. }));
    // What the user was shown is not what would be replaced.
    for number in [0, 2] {
        let error = try_it(&pc(), number).to_string();
        assert!(error.contains("the latest is 1"), "{error}");
    }
    v.check_in(&pc(), "P.SLDPRT", &b"two"[..], &with("", &[], &[]))
        .unwrap();
    v.check_out(&pc(), "P.SLDPRT").unwrap();
    assert!(try_it(&pc(), 1).to_string().contains("the latest is 2"));
    assert_eq!(read(v, "P.SLDPRT", 1), "one");
    assert!(!f.object("other").exists());
}

#[test]
fn what_other_records_rest_on_is_never_replaced() {
    let f = fixture();
    let v = &f.v;

    add(v, "Used.SLDPRT", "used", &[]);
    add(v, "Asm.SLDASM", "asm", &["Used.SLDPRT"]);
    refused(&f, "Used.SLDPRT", "version 1 of \"Asm.SLDASM\" uses it");
    // Also by an older version, and by a file that is deleted.
    v.check_out(&pc(), "Asm.SLDASM").unwrap();
    v.check_in(&pc(), "Asm.SLDASM", &b"asm 2"[..], &with("", &[], &[]))
        .unwrap();
    v.delete(&pc(), "Asm.SLDASM").unwrap();
    refused(&f, "Used.SLDPRT", "version 1 of \"Asm.SLDASM\" uses it");

    add(v, "Released.SLDPRT", "released", &[]);
    release(v, "Released.SLDPRT");
    refused(&f, "Released.SLDPRT", "released as revision 0");
    go(v, "Released.SLDPRT", "new-revision", "");
    refused(&f, "Released.SLDPRT", "released as revision 0");
    // The one after it is free again.
    v.check_out(&pc(), "Released.SLDPRT").unwrap();
    v.check_in(&pc(), "Released.SLDPRT", &b"next"[..], &with("", &[], &[]))
        .unwrap();
    replace(v, "Released.SLDPRT", "next, better", &[]).unwrap();
    assert_eq!(read(v, "Released.SLDPRT", 1), "released");

    // Somebody has looked at it and signed, even though it was sent back.
    add(v, "Checked.SLDPRT", "checked", &[]);
    go(v, "Checked.SLDPRT", "check", "Checked");
    refused(&f, "Checked.SLDPRT", "change of state to Checked");
    go(v, "Checked.SLDPRT", "check-back", "");
    refused(&f, "Checked.SLDPRT", "change of state to Checked");
}

/// Renaming gives the files that use it a new version, which carries the revision along.
#[test]
fn a_version_that_renaming_made_of_a_released_one_is_not_replaced() {
    let f = fixture();
    let v = &f.v;
    add(v, "P.SLDPRT", "part", &[]);
    add(v, "Asm.SLDASM", "asm", &["P.SLDPRT"]);
    add(v, "Work.SLDASM", "work", &["P.SLDPRT"]);
    release(v, "P.SLDPRT");
    release(v, "Asm.SLDASM");
    let update = |name: &str, content: &str| Update {
        name: name.into(),
        version: 1,
        checksum: sum(content),
        size: content.len() as u64,
    };
    let change = Relocation {
        moves: vec![vault::Move {
            name: "P.SLDPRT".into(),
            new_name: "Q.SLDPRT".into(),
            folder: String::new(),
        }],
        updates: vec![
            update("Asm.SLDASM", "asm q"),
            update("Work.SLDASM", "work q"),
        ],
    };
    v.relocate(&pc(), &change, &b"asm qwork q"[..]).unwrap();
    refused(&f, "Asm.SLDASM", "released as revision 0");
    replace(v, "Work.SLDASM", "work, better", &["Q.SLDPRT"]).unwrap();
    assert_eq!(v.version("Work.SLDASM", None).unwrap().number, 2);
}

/// Sends some of the content, and then nothing.
struct CutOff(&'static [u8]);

impl Read for CutOff {
    fn read(&mut self, to: &mut [u8]) -> io::Result<usize> {
        match self.0.read(to)? {
            0 => Err(io::ErrorKind::ConnectionReset.into()),
            read => Ok(read),
        }
    }
}

#[test]
fn an_upload_that_fails_leaves_the_old_version_whole() {
    let f = fixture();
    let v = &f.v;
    add(v, "P.SLDPRT", "one", &[]);
    let before = v.version("P.SLDPRT", None).unwrap();
    v.check_out(&pc(), "P.SLDPRT").unwrap();
    let details = with("", &[("Description", "New")], &[]);
    let cut_off = v.overwrite(&pc(), "P.SLDPRT", 1, CutOff(b"tw"), &details);
    assert!(matches!(cut_off, Err(Error::Io { .. })));
    let expected = CheckIn {
        expected: Some(sum("two")),
        ..details.clone()
    };
    let damaged = v.overwrite(&pc(), "P.SLDPRT", 1, &b"tw0"[..], &expected);
    assert!(matches!(damaged, Err(Error::ChecksumMismatch { .. })));

    // Something in the way of the very last step takes all the others back.
    f.sql()
        .execute_batch(
            "CREATE TRIGGER in_the_way BEFORE INSERT ON log WHEN NEW.action = 'overwrite'
             BEGIN SELECT RAISE(ABORT, 'in the way'); END;",
        )
        .unwrap();
    v.overwrite(&pc(), "P.SLDPRT", 1, &b"two"[..], &details)
        .unwrap_err();
    f.sql().execute_batch("DROP TRIGGER in_the_way").unwrap();

    assert_eq!(v.version("P.SLDPRT", None).unwrap(), before);
    assert_eq!(read(v, "P.SLDPRT", 1), "one");
    assert!(v.card("P.SLDPRT", None).unwrap().fields.is_empty());
    assert!(v.file("P.SLDPRT").unwrap().checkout.is_some());
    assert_eq!(f.left_in_incoming(), 0);
    // And then it works.
    v.overwrite(&pc(), "P.SLDPRT", 1, &b"two"[..], &details)
        .unwrap();
    assert_eq!(read(v, "P.SLDPRT", 1), "two");
}

const DAY: Duration = Duration::from_secs(24 * 60 * 60);

#[test]
fn replaced_content_is_removed_later_and_only_if_nothing_else_needs_it() {
    let f = fixture();
    let v = &f.v;
    add(v, "P.SLDPRT", "gone", &[]);
    add(v, "Shared.SLDPRT", "shared", &[]);
    add(v, "Copy.SLDPRT", "shared", &[]);
    replace(v, "P.SLDPRT", "new", &[]).unwrap();
    replace(v, "Shared.SLDPRT", "newer", &[]).unwrap();

    // A backup that began before may still be copying it.
    assert_eq!(v.clean_overwritten(DAY).unwrap(), 0);
    assert!(f.object("gone").exists());

    // Replaced long ago, but stored again just now by someone whose check-in isn't done yet.
    let long_ago = Duration::from_millis(1);
    std::thread::sleep(Duration::from_millis(5));
    f.sql()
        .execute_batch(
            "DROP TRIGGER overwritten_no_update;
             UPDATE overwritten SET replaced_at = '2020-01-01T00:00:00.000Z';",
        )
        .unwrap();
    assert_eq!(v.clean_overwritten(DAY).unwrap(), 0);

    assert_eq!(v.clean_overwritten(long_ago).unwrap(), 1);
    assert!(!f.object("gone").exists());
    assert!(f.object("shared").exists());
    assert_eq!(read(v, "Copy.SLDPRT", 1), "shared");
    // Nothing misses it: not the check, not a backup, not a second round.
    assert!(v.verify().unwrap().problems.is_empty());
    assert_eq!(v.clean_overwritten(long_ago).unwrap(), 0);
    let backup = f.dir.path().join("backup");
    assert!(v.back_up(&backup).unwrap().problems.is_empty());
    let restored = f.dir.path().join("restored");
    assert!(
        Vault::restore(&backup, &restored)
            .unwrap()
            .problems
            .is_empty()
    );
    let restored = Vault::open(&restored).unwrap();
    assert_eq!(
        restored.history("P.SLDPRT").unwrap(),
        v.history("P.SLDPRT").unwrap()
    );
    assert_eq!(restored.clean_overwritten(long_ago).unwrap(), 0);

    // The same content can come back.
    add(v, "Again.SLDPRT", "gone", &[]);
    std::thread::sleep(Duration::from_millis(5));
    assert_eq!(v.clean_overwritten(long_ago).unwrap(), 0);
    assert_eq!(read(v, "Again.SLDPRT", 1), "gone");
}

/// A backup has the database as it was at its start, and then takes the content.
#[test]
fn a_backup_made_before_the_content_was_replaced_stays_whole() {
    let f = fixture();
    let v = &f.v;
    add(v, "P.SLDPRT", "one", &[]);
    let backup = f.dir.path().join("backup");
    v.back_up(&backup).unwrap();
    replace(v, "P.SLDPRT", "two", &[]).unwrap();
    let restored = f.dir.path().join("restored");
    Vault::restore(&backup, &restored).unwrap();
    let restored = Vault::open(&restored).unwrap();
    assert_eq!(read(&restored, "P.SLDPRT", 1), "one");
}

/// The database itself refuses to lose history, whatever the program above it does.
#[test]
fn the_database_only_lets_a_noted_version_change() {
    let f = fixture();
    let v = &f.v;
    v.add(
        &pc(),
        "Used.SLDPRT",
        &b"used"[..],
        &with("", &[("Description", "Kept")], &[]),
    )
    .unwrap();
    add(v, "Asm.SLDASM", "asm", &["Used.SLDPRT"]);
    v.add_dropped(&pc(), "Dropped.SLDPRT", "", &b"dropped"[..], None)
        .unwrap();
    replace(v, "Asm.SLDASM", "asm 2", &["Used.SLDPRT"]).unwrap();
    let db = f.sql();
    for refused in [
        "UPDATE versions SET checksum = checksum",
        "UPDATE versions SET created_at = '2020-01-01T00:00:00.000Z'",
        "DELETE FROM versions",
        "DELETE FROM card_values",
        "DELETE FROM version_references",
        "DELETE FROM unread_versions",
        "DELETE FROM overwritten",
        "UPDATE overwritten SET comment = ''",
        // A version that something uses can't even be noted as replaced.
        "INSERT INTO overwritten (version_id, checksum, size, comment, created_at, user, computer)
         SELECT v.id, checksum, size, comment, created_at, user, computer
         FROM versions v JOIN version_references r ON r.child_id = v.id",
    ] {
        assert!(db.execute(refused, []).is_err(), "{refused}");
    }
}

#[test]
fn a_file_that_nobody_read_stays_unread_until_solidworks_reads_it() {
    let f = fixture();
    let v = &f.v;
    v.add_dropped(&pc(), "P.SLDPRT", "", &b"one"[..], None)
        .unwrap();
    v.check_out(&pc(), "P.SLDPRT").unwrap();
    let unread = v.overwrite(&pc(), "P.SLDPRT", 1, &b"two"[..], &CheckIn::default());
    assert!(unread.unwrap().unread);
    let read = replace(v, "P.SLDPRT", "three", &[]).unwrap();
    assert!(!read.unread);
    // A file's references can't be lost by not mentioning them.
    add(v, "Asm.SLDASM", "asm", &["P.SLDPRT"]);
    v.check_out(&pc(), "Asm.SLDASM").unwrap();
    let silent = v.overwrite(&pc(), "Asm.SLDASM", 1, &b"asm 2"[..], &CheckIn::default());
    assert!(matches!(silent, Err(Error::ReferencesNotStated(_))));
}

/// Only a move that signs nothing and approves nothing leaves a version free, such as one from a
/// state where files wait to be worked on.
#[test]
fn a_plain_change_of_state_is_no_obstacle_and_a_job_is() {
    let f = fixture();
    let v = &f.v;
    add(v, "P.SLDPRT", "one", &[]);
    let log = |to: &str| {
        f.sql()
            .execute(
                "INSERT INTO log (user, computer, action, file_id, version_id, transition,
                     from_state, to_state)
                 SELECT 'k', 'PC', 'step', file_id, id, 'Step', 'Waiting', ?1 FROM versions",
                [to],
            )
            .unwrap();
    };
    log("In Work");
    assert_eq!(v.overwritable("P.SLDPRT").unwrap(), (1, None));
    f.sql()
        .execute_batch(
            "INSERT INTO jobs (file_id, version_id, action, user)
             SELECT file_id, id, '{}', 'k' FROM versions",
        )
        .unwrap();
    refused(&f, "P.SLDPRT", "other files were made from it");
    // A state that no longer goes by that name may have been one that approves.
    add(v, "Q.SLDPRT", "q", &[]);
    log("Old Name");
    refused(&f, "Q.SLDPRT", "change of state to Old Name");
}

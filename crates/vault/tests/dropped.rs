//! Files put into the vault folder in File Explorer, which nobody has read.

use tempfile::TempDir;
use vault::{Actor, CheckIn, Error, Move, Relocation, Said, Vault, Which};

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

fn drop_in(v: &Vault, name: &str, folder: &str) -> vault::Result<vault::Version> {
    v.add_dropped(&pc(), name, folder, name.as_bytes(), None)
}

fn go(v: &Vault, name: &str, key: &'static str) -> vault::Result<vault::FileInfo> {
    let said = Said {
        comment: None,
        values: [("Checked By", "ab"), ("Checked Date", "2026-01-02")]
            .map(|(name, value)| (name.to_owned(), value.to_owned()))
            .into(),
    };
    v.transition(&pc(), name, Which::Key(key), &said)
}

#[test]
fn it_is_checked_in_where_it_lay_and_marked_if_solidworks_has_to_read_it() {
    let (_dir, v) = vault();
    let part = drop_in(&v, "A.SLDPRT", "Projects/One/Deep").unwrap();
    assert!(part.unread);
    assert_eq!(part.comment, "Added from File Explorer");
    let file = v.file("A.SLDPRT").unwrap();
    assert!(file.unread && file.checkout.is_none());
    assert_eq!(file.folder, "Projects/One/Deep");
    assert_eq!(file.part_number.as_deref(), Some("P-00001"));
    assert!(v.card("A.SLDPRT", None).unwrap().unread);
    assert!(v.folders().unwrap().contains(&"Projects/One".to_owned()));

    // A folder that is there keeps its spelling.
    let text = drop_in(&v, "notes.txt", "projects/one").unwrap();
    assert!(!text.unread);
    assert_eq!(v.file("notes.txt").unwrap().folder, "Projects/One");
}

#[test]
fn a_name_that_is_taken_is_refused_with_where_it_is() {
    let (_dir, v) = vault();
    drop_in(&v, "A.SLDPRT", "Projects").unwrap();
    let said = |name: &str| drop_in(&v, name, "Elsewhere").unwrap_err().to_string();
    assert_eq!(
        said("a.sldprt"),
        "the vault already has that name: \"A.SLDPRT\", in Projects"
    );
    let change = Relocation {
        moves: vec![Move {
            name: "A.SLDPRT".into(),
            new_name: "B.SLDPRT".into(),
            folder: "Projects".into(),
        }],
        updates: Vec::new(),
    };
    v.relocate(&pc(), &change, std::io::empty()).unwrap();
    assert!(said("A.SLDPRT").contains("\"B.SLDPRT\", in Projects"));
    v.delete(&pc(), "B.SLDPRT").unwrap();
    assert!(said("B.SLDPRT").contains("deleted"));
    // Nothing of a refused file is kept.
    assert!(!v.folders().unwrap().contains(&"Elsewhere".to_owned()));
}

#[test]
fn it_is_not_checked_approved_or_released_before_solidworks_has_read_it() {
    let (_dir, v) = vault();
    drop_in(&v, "A.SLDPRT", "").unwrap();
    let refused = go(&v, "A.SLDPRT", "check").unwrap_err();
    assert!(matches!(refused, Error::Unread(_)), "{refused}");
    assert!(refused.to_string().contains("check it in once"));
    assert_eq!(v.file("A.SLDPRT").unwrap().state_key, "in_work");

    // A check-in that says nothing about references has read nothing.
    v.check_out(&pc(), "A.SLDPRT").unwrap();
    let silent = v
        .check_in(&pc(), "A.SLDPRT", &b"changed"[..], &CheckIn::default())
        .unwrap();
    assert!(silent.unread);

    // SOLIDWORKS says what it uses, even when that is nothing.
    v.check_out(&pc(), "A.SLDPRT").unwrap();
    let read = CheckIn {
        references: Some(Vec::new()),
        ..CheckIn::default()
    };
    let read = v.check_in(&pc(), "A.SLDPRT", &b"read"[..], &read).unwrap();
    assert!(!read.unread);
    assert!(!v.file("A.SLDPRT").unwrap().unread);
    assert!(v.history("A.SLDPRT").unwrap()[1].unread);
    go(&v, "A.SLDPRT", "check").unwrap();
}

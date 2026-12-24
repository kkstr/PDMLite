//! Runs the real program, the way it is used.

use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::time::Instant;

use tempfile::TempDir;

fn command(dir: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_pdm"));
    command
        .current_dir(dir)
        .env("PDM_VAULT", dir.join("vault"))
        .env("PDM_USER", "k")
        .env("PDM_COMPUTER", "PC")
        .args(args);
    command
}

fn run(dir: &Path, args: &[&str]) -> Output {
    command(dir, args).output().unwrap()
}

#[track_caller]
fn ok(dir: &Path, args: &[&str]) -> String {
    let output = run(dir, args);
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{args:?}: {errors}");
    String::from_utf8(output.stdout).unwrap()
}

#[track_caller]
fn refused(dir: &Path, args: &[&str], reason: &str) {
    let output = run(dir, args);
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(
        !output.status.success(),
        "{args:?} should have been refused"
    );
    assert!(errors.contains(reason), "{args:?}: {errors}");
}

fn read_only(path: &Path) -> bool {
    fs::metadata(path).unwrap().permissions().readonly()
}

#[test]
fn a_day_of_work() {
    let temp = TempDir::new().unwrap();
    let dir = temp.path();
    let part = dir.join("Part.SLDPRT");
    ok(dir, &["init"]);
    fs::write(&part, "one").unwrap();
    ok(dir, &["add", "Part.SLDPRT", "-m", "first"]);
    assert!(read_only(&part));

    ok(dir, &["checkout", "part.sldprt"]);
    assert!(!read_only(&part));
    fs::write(&part, "two").unwrap();

    // The assembly would be recorded against a part that isn't in the vault.
    fs::write(dir.join("Asm.SLDASM"), "asm").unwrap();
    refused(
        dir,
        &["add", "Asm.SLDASM", "--uses", "Part.SLDPRT"],
        "not in the vault",
    );

    // Edits that were never checked in are not overwritten.
    refused(dir, &["get", "Part.SLDPRT"], "not in the vault");
    assert_eq!(fs::read_to_string(&part).unwrap(), "two");
    ok(dir, &["checkin", "Part.SLDPRT"]);
    assert!(read_only(&part));

    // With version 1 on disk, version 1 is what the assembly uses, though 2 is the latest.
    ok(dir, &["get", "Part.SLDPRT", "--version", "1"]);
    assert_eq!(fs::read_to_string(&part).unwrap(), "one");
    ok(dir, &["add", "Asm.SLDASM", "--uses", "Part.SLDPRT*4"]);
    assert_eq!(
        ok(dir, &["uses", "Asm.SLDASM"]).trim(),
        "Part.SLDPRT  v1  x4"
    );
    assert_eq!(
        ok(dir, &["where-used", "Part.SLDPRT", "--version", "2"]),
        ""
    );

    ok(dir, &["backup", "backup"]);
    ok(dir, &["--vault", "restored", "restore", "backup"]);
    assert_eq!(ok(dir, &["--vault", "restored", "log"]), ok(dir, &["log"]));
    ok(dir, &["--vault", "restored", "verify"]);
}

#[test]
fn a_refused_check_out_leaves_the_file_free() {
    let temp = TempDir::new().unwrap();
    let dir = temp.path();
    ok(dir, &["init"]);
    fs::write(dir.join("a.txt"), "one").unwrap();
    ok(dir, &["add", "a.txt"]);
    fs::create_dir(dir.join("other")).unwrap();
    fs::write(dir.join("other/a.txt"), "unknown edits").unwrap();
    refused(
        dir,
        &["checkout", "a.txt", "--to", "other"],
        "not in the vault",
    );
    assert_eq!(ok(dir, &["list"]).trim(), "a.txt  v1  In Work");
}

#[test]
fn verify_fails_loudly_on_damage() {
    let temp = TempDir::new().unwrap();
    let dir = temp.path();
    ok(dir, &["init"]);
    fs::write(dir.join("a.txt"), "one").unwrap();
    ok(dir, &["add", "a.txt"]);
    let shard = fs::read_dir(dir.join("vault/objects"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let object = fs::read_dir(shard).unwrap().next().unwrap().unwrap().path();
    fs::write(object, "0ne").unwrap();
    refused(dir, &["verify"], "damaged");

    // The nightly backup is still made, says so, and keeps every older one.
    fs::write(dir.join("b.txt"), "two").unwrap();
    ok(dir, &["add", "b.txt"]);
    ok(dir, &["backup-prepare", "drive"]);
    let nightly = ["backup-rotate", "drive", "--keep", "1"];
    refused(dir, &nightly, "damaged");
    refused(dir, &nightly, "No old backup was removed");
    let made = fs::read_dir(dir.join("drive")).unwrap();
    assert_eq!(
        made.filter(|e| e.as_ref().unwrap().path().is_dir()).count(),
        2
    );
}

#[test]
fn a_step_is_taken_by_its_name() {
    let temp = TempDir::new().unwrap();
    let dir = temp.path();
    ok(dir, &["init"]);
    fs::write(dir.join("a.txt"), "one").unwrap();
    ok(dir, &["add", "a.txt"]);
    refused(dir, &["step", "a.txt", "Start Work"], "It has: ");
    checked_and_approved(dir, "a.txt");
    let said = ok(dir, &["step", "a.txt", "release"]);
    assert!(said.contains("Released"), "{said}");
}

/// Kills check-ins at many different moments. Each must have happened completely or not at all.
#[test]
fn killed_check_ins_never_leave_a_broken_version() {
    let temp = TempDir::new().unwrap();
    let dir = temp.path();
    let file = dir.join("big.bin");
    let write = |i: u32| {
        let mut content = vec![0x5a; 8 * 1024 * 1024];
        content[..4].copy_from_slice(&i.to_le_bytes());
        fs::write(&file, content).unwrap();
    };
    ok(dir, &["init"]);
    write(0);
    ok(dir, &["add", "big.bin"]);
    ok(dir, &["checkout", "big.bin"]);
    write(1);
    let start = Instant::now();
    ok(dir, &["checkin", "big.bin"]);
    let normal = start.elapsed();

    let (rounds, mut version, mut killed) = (24, 2, 0);
    for i in 0..rounds {
        ok(dir, &["checkout", "big.bin"]);
        write(i + 2);
        let mut child = command(dir, &["checkin", "big.bin"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        std::thread::sleep(normal.mul_f64(f64::from(i) / f64::from(rounds) * 1.2));
        let _ = child.kill();
        killed += u32::from(!child.wait().unwrap().success());

        ok(dir, &["verify"]);
        let list = ok(dir, &["list"]);
        if list.contains("checked out") {
            // Not checked in: the version is unchanged, and trying again works.
            assert!(list.contains(&format!("v{version} ")), "{list}");
            ok(dir, &["checkin", "big.bin"]);
        }
        version += 1;
        assert_eq!(
            ok(dir, &["list"]).trim(),
            format!("big.bin  v{version}  In Work")
        );
    }
    assert!(
        killed > 0,
        "no check-in was interrupted, so this proved nothing"
    );
    ok(dir, &["verify"]);
}

#[test]
fn an_old_assembly_can_be_fetched_whole() {
    let temp = TempDir::new().unwrap();
    let dir = temp.path();
    ok(dir, &["init"]);
    fs::write(dir.join("P.SLDPRT"), "one").unwrap();
    fs::write(dir.join("A.SLDASM"), "asm").unwrap();
    ok(dir, &["add", "P.SLDPRT"]);
    ok(dir, &["add", "A.SLDASM", "--uses", "P.SLDPRT"]);
    ok(dir, &["checkout", "P.SLDPRT"]);
    fs::write(dir.join("P.SLDPRT"), "two").unwrap();
    ok(dir, &["checkin", "P.SLDPRT"]);

    ok(
        dir,
        &["get", "A.SLDASM", "--with-references", "--to", "old"],
    );
    assert_eq!(fs::read_to_string(dir.join("old/P.SLDPRT")).unwrap(), "one");
    assert!(read_only(&dir.join("old/P.SLDPRT")));

    // One file that can't be replaced stops the whole set.
    fs::create_dir(dir.join("busy")).unwrap();
    fs::write(dir.join("busy/P.SLDPRT"), "unknown edits").unwrap();
    let get = ["get", "A.SLDASM", "--with-references", "--to", "busy"];
    refused(dir, &get, "not in the vault");
    assert!(!dir.join("busy/A.SLDASM").exists());

    refused(dir, &["delete", "P.SLDPRT"], "A.SLDASM");
    ok(dir, &["delete", "A.SLDASM"]);
    assert_eq!(
        ok(dir, &["list", "--deleted"]).trim(),
        "A.SLDASM  v1  In Work"
    );
    ok(dir, &["recover", "A.SLDASM"]);
}

fn checked_and_approved(dir: &Path, name: &str) {
    ok(dir, &["check", name, "--initials", "ab"]);
    ok(
        dir,
        &["approve", name, "--initials", "cd", "--date", "2026-01-02"],
    );
}

#[test]
fn a_part_goes_through_the_workflow() {
    let temp = TempDir::new().unwrap();
    let dir = temp.path();
    ok(dir, &["init"]);
    fs::write(dir.join("P.SLDPRT"), "one").unwrap();
    ok(
        dir,
        &[
            "add",
            "P.SLDPRT",
            "--set",
            "Material=S355",
            "--set",
            "Description=a = b",
        ],
    );
    refused(dir, &["release", "P.SLDPRT"], "checked and approved first");
    ok(dir, &["check", "P.SLDPRT", "--initials", "ab"]);
    ok(dir, &["send-back", "P.SLDPRT", "-m", "wrong hole"]);
    checked_and_approved(dir, "P.SLDPRT");
    assert_eq!(
        ok(dir, &["release", "P.SLDPRT"]).trim(),
        "P.SLDPRT is now Released, revision 0"
    );
    refused(dir, &["checkout", "P.SLDPRT"], "Released");
    let finish = ["finish-minor-edit", "P.SLDPRT", "--initials", "ab"];
    refused(dir, &finish, "isn't possible");
    let card = ok(dir, &["card", "P.SLDPRT"]);
    for (field, value) in [
        ("Part Number", "P-00001"),
        ("Material", "S355"),
        ("Description", "a = b"),
        ("Checked By", "AB"),
        ("Approved By", "CD"),
    ] {
        let line = card.lines().find(|line| line.starts_with(field)).unwrap();
        assert!(line.ends_with(value), "{line}");
    }
    ok(dir, &["new-revision", "P.SLDPRT"]);
    checked_and_approved(dir, "P.SLDPRT");
    ok(dir, &["release", "P.SLDPRT"]);
    assert_eq!(ok(dir, &["revisions", "P.SLDPRT"]).lines().count(), 2);
    ok(dir, &["move", "P.SLDPRT", "Projects/Bracket"]);
    let list = ok(dir, &["list"]);
    assert_eq!(list.trim(), "Projects/Bracket/P.SLDPRT  v1  Released rev 1");
    refused(
        dir,
        &["rename", "P.SLDPRT", "P.txt"],
        "can't change the type",
    );
    ok(dir, &["rename", "P.SLDPRT", "Q.SLDPRT"]);
    assert!(ok(dir, &["log"]).contains("Q.SLDPRT  was P.SLDPRT"));
    refused(dir, &["retire", "P.SLDPRT"], "is now called \"Q.SLDPRT\"");
    ok(dir, &["rename", "Q.SLDPRT", "P.SLDPRT"]);
    ok(dir, &["retire", "P.SLDPRT"]);
    ok(dir, &["reinstate", "P.SLDPRT"]);
}

#[test]
fn jobs_are_recorded_whether_they_work_or_not() {
    let temp = TempDir::new().unwrap();
    let dir = temp.path();
    let pdm = env!("CARGO_BIN_EXE_pdm");
    ok(dir, &["init"]);
    let record = || fs::read_to_string(dir.join("vault/jobs/backup.json")).unwrap();
    let rotate = ["run-job", "backup", "--", pdm, "backup-rotate", "drive"];
    refused(dir, &rotate, "Is the backup drive connected");
    assert!(record().contains("Is the backup drive connected"));
    ok(dir, &["backup-prepare", "drive"]);
    ok(dir, &rotate);
    assert!(record().contains("\"error\":null"));
    refused(
        dir,
        &["run-job", "backup", "--", "no-such-program"],
        "could not start",
    );
    refused(
        dir,
        &["run-job", "typo", "--", pdm, "list"],
        "invalid value",
    );

    // Even a vault that can't be opened gets its failure recorded.
    fs::write(dir.join("vault/vault.db"), "not a database").unwrap();
    refused(dir, &rotate, "backup failed");
    assert!(record().contains("database"));
}

#[test]
fn the_password_is_read_from_standard_input() {
    let temp = TempDir::new().unwrap();
    let dir = temp.path();
    ok(dir, &["init"]);
    // Made as the test runs, so that no password is ever written down.
    let password = format!("{:?}", Instant::now()).replace(['\n', '\r'], "");
    let set = |typed: &str| {
        let mut child = command(dir, &["password-set", "owner"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut input = child.stdin.take().unwrap();
        input.write_all(typed.as_bytes()).unwrap();
        drop(input);
        child.wait_with_output().unwrap()
    };
    let short = set("1234567\n");
    assert!(String::from_utf8_lossy(&short.stderr).contains("at least 8"));
    // As Windows PowerShell pipes a line: a mark in front, and two characters at the end.
    let done = set(&format!("\u{feff}{password}\r\n"));
    assert!(done.status.success(), "{done:?}");
    let said = [done.stdout, done.stderr].concat();
    assert!(!String::from_utf8_lossy(&said).contains(&password));

    let vault = vault::Vault::open(&dir.join("vault")).unwrap();
    vault.sign_in("owner", &password, "LAPTOP", true).unwrap();
    let keys = ok(dir, &["key-list"]);
    assert!(
        keys.contains("LAPTOP  owner  read and write  signed in"),
        "{keys}"
    );
}

#[test]
fn an_administrator_can_be_got_back_on_the_server() {
    let temp = TempDir::new().unwrap();
    let dir = temp.path();
    ok(dir, &["init"]);
    refused(dir, &["admin-restore", "nobody"], "no user called");
    let password = format!("pw {:?}", Instant::now());
    {
        let vault = vault::Vault::open(&dir.join("vault")).unwrap();
        let actor = vault::Actor {
            user: "test".into(),
            computer: "test".into(),
        };
        let user = |name: &str, groups: &[i64]| vault::NewUser {
            username: name.into(),
            full_name: String::new(),
            password: password.clone(),
            groups: groups.to_vec(),
            initials: String::new(),
        };
        vault.add_user(&actor, &user("boss", &[1])).unwrap();
        let other = vault.add_user(&actor, &user("other", &[2])).unwrap();
        let change = serde_json::from_value(serde_json::json!({
            "username": "other", "full_name": "", "enabled": false, "groups": [2],
            "changed": other.changed,
        }))
        .unwrap();
        vault.change_user(&actor, other.id, &change).unwrap();
    }
    assert!(ok(dir, &["user-list"]).contains("other  Users  disabled"));
    ok(dir, &["admin-restore", "other"]);
    let users = ok(dir, &["user-list"]);
    assert!(users.contains("other  Administrators, Users\n"), "{users}");
    let log = ok(dir, &["admin-log", "--limit", "1"]);
    assert!(log.contains("enabled other as an administrator"), "{log}");
    assert!(!log.contains(&password));
}

#[test]
fn a_mistyped_name_makes_no_administrator() {
    let temp = TempDir::new().unwrap();
    let dir = temp.path();
    ok(dir, &["init"]);
    let password = format!("pw {:?}", Instant::now());
    let set = |args: &[&str]| {
        let mut child = command(dir, args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut input = child.stdin.take().unwrap();
        // A refused command may have stopped reading already.
        let _ = writeln!(input, "{password}");
        drop(input);
        child.wait_with_output().unwrap()
    };
    assert!(set(&["password-set", "owner"]).status.success());
    let refused = set(&["password-set", "ownr"]);
    assert!(!refused.status.success());
    let said = String::from_utf8_lossy(&refused.stderr);
    assert!(said.contains("There are: owner"), "{said}");
    assert!(!ok(dir, &["user-list"]).contains("ownr"));
    // The same name in another case is the same user.
    assert!(set(&["password-set", "OWNER"]).status.success());
    let made = set(&["password-set", "second", "--new-administrator"]);
    assert!(made.status.success(), "{made:?}");
    assert!(ok(dir, &["user-list"]).contains("second  Administrators"));
}

#[test]
fn a_check_in_can_replace_the_latest_version() {
    let temp = TempDir::new().unwrap();
    let dir = temp.path();
    let part = dir.join("P.SLDPRT");
    ok(dir, &["init"]);
    fs::write(&part, "one").unwrap();
    ok(dir, &["add", "P.SLDPRT", "-m", "first"]);
    refused(
        dir,
        &["checkin", "P.SLDPRT", "--replace"],
        "not checked out",
    );
    ok(dir, &["checkout", "P.SLDPRT"]);
    fs::write(&part, "two").unwrap();
    let said = ok(dir, &["checkin", "P.SLDPRT", "--replace", "-m", "better"]);
    assert_eq!(said.trim(), "Stored P.SLDPRT as version 1");
    let history = ok(dir, &["history", "P.SLDPRT"]);
    let lines: Vec<_> = history.lines().collect();
    assert_eq!(lines.len(), 2, "{history}");
    assert!(lines[0].starts_with("v1") && lines[0].ends_with("better"));
    assert!(lines[1].contains("replaced") && lines[1].ends_with("first"));

    fs::write(dir.join("A.SLDASM"), "asm").unwrap();
    ok(dir, &["add", "A.SLDASM", "--uses", "P.SLDPRT"]);
    ok(dir, &["checkout", "P.SLDPRT"]);
    fs::write(&part, "three").unwrap();
    let reason = "version 1 of \"A.SLDASM\" uses it";
    refused(dir, &["checkin", "P.SLDPRT", "--replace"], reason);
    ok(dir, &["checkin", "P.SLDPRT"]);
    ok(dir, &["verify"]);
}

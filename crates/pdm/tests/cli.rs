//! Runs the real program, the way it is used.

use std::fs;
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
    assert_eq!(ok(dir, &["list"]).trim(), "a.txt  v1");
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
        assert_eq!(ok(dir, &["list"]).trim(), format!("big.bin  v{version}"));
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
    assert_eq!(ok(dir, &["list", "--deleted"]).trim(), "A.SLDASM  v1");
    ok(dir, &["recover", "A.SLDASM"]);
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
    assert_eq!(
        ok(dir, &["release", "P.SLDPRT"]).trim(),
        "P.SLDPRT is now Released, revision 0"
    );
    refused(dir, &["checkout", "P.SLDPRT"], "Released");
    refused(dir, &["finish-minor-edit", "P.SLDPRT"], "isn't possible");
    let card = ok(dir, &["card", "P.SLDPRT"]);
    for (field, value) in [
        ("Part Number", "P-00001"),
        ("Material", "S355"),
        ("Description", "a = b"),
        ("Checked By", "k"),
    ] {
        let line = card.lines().find(|line| line.starts_with(field)).unwrap();
        assert!(line.ends_with(value), "{line}");
    }
    ok(dir, &["new-revision", "P.SLDPRT"]);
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

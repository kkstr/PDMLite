//! Runs the program itself, for what it does around the requests.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::{Child, Command, Stdio};

use vault::Vault;

struct Program(Child);

impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// SQLite puts two files beside the database while anyone has it open, and can't make them on a
/// full disk. If they went after every request, nothing could be downloaded then.
#[test]
fn the_database_stays_open_between_requests() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("vault");
    drop(Vault::create(&root).unwrap());
    let mut program = Program(
        Command::new(env!("CARGO_BIN_EXE_pdm-server"))
            .args(["--listen", "127.0.0.1:0", "--vault"])
            .arg(&root)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let mut line = String::new();
    let mut said = BufReader::new(program.0.stdout.take().unwrap());
    said.read_line(&mut line).unwrap();
    let address = line.trim().rsplit_once("http://").unwrap().1;
    // The server's own housekeeping opens the database too, just after it has started.
    std::thread::sleep(std::time::Duration::from_millis(500));
    for _ in 0..3 {
        let mut stream = TcpStream::connect(address).unwrap();
        stream
            .write_all(b"GET /health HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n")
            .unwrap();
        let mut reply = String::new();
        stream.read_to_string(&mut reply).unwrap();
        assert!(reply.ends_with("ok"), "{reply}");
        for beside in ["vault.db-wal", "vault.db-shm"] {
            assert!(root.join(beside).exists(), "{beside} is gone");
        }
    }
}

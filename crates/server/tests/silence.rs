//! A connection on which nothing moves any more is given up, and a slow one isn't. A computer that
//! goes to sleep halfway would otherwise hold on to the server until it is restarted.

use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::PathBuf;
use std::thread::sleep;
use std::time::Duration;

use tempfile::TempDir;
use vault::{Actor, Checksum, Vault};

const SILENCE: Duration = Duration::from_secs(1);

struct Server {
    dir: TempDir,
    address: SocketAddr,
    key: String,
    reader: String,
    _runtime: tokio::runtime::Runtime,
}

fn start() -> Server {
    let dir = TempDir::new().unwrap();
    let root = dir.path().join("vault");
    let vault = Vault::create(&root).unwrap();
    let key = |computer: &str, can_write| {
        let actor = Actor {
            user: "k".into(),
            computer: computer.into(),
        };
        vault.add_key(&actor, can_write).unwrap()
    };
    let (key, reader) = (key("PC", true), key("READER", false));
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let listener = runtime
        .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
        .unwrap();
    let address = listener.local_addr().unwrap();
    let app = pdm_server::app_with(root, SILENCE);
    runtime.spawn(async move { axum::serve(listener, app).await });
    Server {
        dir,
        address,
        key,
        reader,
        _runtime: runtime,
    }
}

impl Server {
    fn root(&self) -> PathBuf {
        self.dir.path().join("vault")
    }

    fn connect(&self, key: &str, request: &str, length: usize) -> TcpStream {
        let mut stream = TcpStream::connect(self.address).unwrap();
        let wait = Some(Duration::from_secs(20));
        stream.set_read_timeout(wait).unwrap();
        let head = format!(
            "{request} HTTP/1.1\r\nHost: x\r\nConnection: close\r\nAuthorization: Bearer {key}\r\n\
             Content-Length: {length}\r\n\r\n"
        );
        stream.write_all(head.as_bytes()).unwrap();
        stream
    }
}

/// Whatever comes until the server ends the connection. Fails if it never does.
fn rest(mut stream: TcpStream) -> Vec<u8> {
    let mut reply = Vec::new();
    match stream.read_to_end(&mut reply) {
        Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
            panic!("the server is still waiting")
        }
        _ => reply,
    }
}

fn upload(content: &[u8]) -> Vec<u8> {
    let checksum = Checksum::of(content).unwrap().0;
    let line = format!("{{\"checksum\":\"{checksum}\"}}\n");
    [line.as_bytes(), content].concat()
}

#[test]
fn an_upload_that_goes_silent_is_given_up() {
    let s = start();
    let body = upload(&vec![7; 1_000_000]);
    for (key, request) in [
        (&s.key, "POST /api/v1/files/a/add"),
        // Refused at once, and then what is still coming is waited for.
        (&s.reader, "POST /api/v1/files/a/add"),
        (&s.key, "POST /api/v1/folders"),
    ] {
        let mut stream = s.connect(key, request, body.len());
        stream.write_all(&body[..body.len() / 2]).unwrap();
        let reply = rest(stream);
        assert!(!reply.starts_with(b"HTTP/1.1 200"));
    }
    assert_eq!(fs::read_dir(s.root().join("incoming")).unwrap().count(), 0);
    assert!(Vault::open(&s.root()).unwrap().files().unwrap().is_empty());
}

#[test]
fn a_slow_upload_that_keeps_moving_is_not() {
    let s = start();
    let body = upload(&[7; 1000]);
    let mut stream = s.connect(&s.key, "POST /api/v1/files/a/add", body.len());
    // Twice as long as the silence that is allowed.
    for piece in body.chunks(body.len().div_ceil(8)) {
        stream.write_all(piece).unwrap();
        sleep(SILENCE / 4);
    }
    let reply = String::from_utf8(rest(stream)).unwrap();
    assert!(reply.starts_with("HTTP/1.1 200"), "{reply}");
}

#[test]
fn a_download_is_given_up_only_when_nobody_reads_it_for_long() {
    let s = start();
    // More than the system keeps for a connection by itself.
    let size = 100_000_000;
    let actor = Actor {
        user: "k".into(),
        computer: "PC".into(),
    };
    let vault = Vault::open(&s.root()).unwrap();
    let nothing = Default::default();
    vault
        .add(&actor, "a", std::io::repeat(7).take(size), &nothing)
        .unwrap();
    let get = "GET /api/v1/files/a/versions/1/content";
    let whole = rest(s.connect(&s.key, get, 0)).len() as u64;
    assert!(whole > size);
    // On a slow line, the server sees nothing move until much of what the system holds for the
    // connection has gone out, which can take longer than a silence while uploading may.
    let stream = s.connect(&s.key, get, 0);
    sleep(SILENCE * 3);
    assert_eq!(rest(stream).len() as u64, whole, "a slow one was cut off");
    let stream = s.connect(&s.key, get, 0);
    sleep(SILENCE * 15);
    let got = rest(stream).len() as u64;
    assert!(got < size, "{got} bytes came");
}

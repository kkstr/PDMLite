//! A server that goes silent or answers slowly. SOLIDWORKS waits for the helper, so a request must
//! always end, and one that is still moving must be left to finish.

use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread;
use std::time::{Duration, Instant};

use pdm_helper::client::{Client, Patience, UploadHeader};
use vault::{FileInfo, Version};

/// Long enough for a busy test machine, short enough to wait for.
const SILENCE: Duration = Duration::from_secs(1);

/// A server that does `serve` with the one connection it gets.
fn server(serve: impl FnOnce(TcpStream) + Send + 'static) -> Client {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    thread::spawn(move || serve(listener.accept().unwrap().0));
    Client::with_patience(&address, "key", Patience { silence: SILENCE })
}

/// Keeps the connection open and says nothing more.
fn silence(_stream: TcpStream) {
    thread::sleep(Duration::from_secs(120));
}

/// Reads a request without a body, or a chunked one, to its end.
fn take_request(stream: &mut TcpStream, pause_every_megabyte: Duration) {
    let (mut head, mut tail, mut since) = (Vec::new(), Vec::new(), 0);
    let mut piece = vec![0; 64 * 1024];
    loop {
        let length = stream.read(&mut piece).unwrap();
        assert!(length > 0, "the request was cut off");
        if head.len() < 1024 {
            head.extend_from_slice(&piece[..length]);
        }
        tail.extend_from_slice(&piece[..length]);
        tail.drain(..tail.len().saturating_sub(5));
        since += length;
        if since >= 1024 * 1024 {
            since = 0;
            thread::sleep(pause_every_megabyte);
        }
        let chunked = String::from_utf8_lossy(&head).contains("chunked");
        let end: &[u8] = if chunked { b"0\r\n\r\n" } else { b"\r\n\r\n" };
        if tail.ends_with(end) {
            return;
        }
    }
}

fn reply(stream: &mut TcpStream, body: &str) {
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
}

fn version() -> String {
    let checksum = "0".repeat(64);
    format!(
        r#"{{"number":2,"checksum":"{checksum}","size":1,"comment":"","at":"","user":"k","computer":"PC"}}"#
    )
}

fn upload(client: &Client, megabytes: usize) -> anyhow::Result<Version> {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("P.SLDPRT");
    fs::write(&file, vec![7; megabytes * 1024 * 1024]).unwrap();
    let header = UploadHeader {
        configurations: None,
        active_configuration: None,
        version: None,
        checksum: "0".repeat(64),
        comment: "",
        references: Vec::new(),
        card: &Default::default(),
    };
    client.upload("P.SLDPRT", "check-in", &header, &file)
}

/// The request ends, and soon.
#[track_caller]
fn gives_up<T>(request: impl FnOnce() -> anyhow::Result<T>) -> String {
    let start = Instant::now();
    let Err(error) = request() else {
        panic!("a silent server was taken for an answer");
    };
    assert!(start.elapsed() < Duration::from_secs(30), "{error:#}");
    format!("{error:#}")
}

#[test]
fn a_silent_server_ends_a_question() {
    let client = server(silence);
    let error = gives_up(|| client.files());
    assert!(error.contains("can't be reached"), "{error}");
    assert!(!error.contains("may have been stored"), "{error}");
}

#[test]
fn a_silent_server_after_a_change_says_it_may_be_stored() {
    let client = server(silence);
    let error = gives_up(|| client.act::<FileInfo>("P.SLDPRT", "release"));
    assert!(error.contains("may have been stored"), "{error}");

    let client = server(silence);
    let error = gives_up(|| client.move_to("P.SLDPRT", "Jigs"));
    assert!(error.contains("may have been stored"), "{error}");

    let client = server(silence);
    let error = gives_up(|| client.relocate(&Default::default(), &[]));
    assert!(error.contains("may have been stored"), "{error}");

    // Small enough to be sent in full, so it is the answer that never comes.
    let client = server(|mut stream| {
        take_request(&mut stream, Duration::ZERO);
        silence(stream);
    });
    let error = gives_up(|| upload(&client, 1));
    assert!(error.contains("may have been stored"), "{error}");
}

#[test]
fn an_upload_that_is_no_longer_taken_ends() {
    // Far more than the connection can hold, so sending comes to a stop.
    let client = server(silence);
    let error = gives_up(|| upload(&client, 64));
    assert!(error.contains("may have been stored"), "{error}");
}

#[test]
fn an_answer_cut_off_after_a_change_says_it_may_be_stored() {
    let client = server(|mut stream| {
        take_request(&mut stream, Duration::ZERO);
        write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: 500\r\n\r\n{{").unwrap();
        silence(stream);
    });
    let error = gives_up(|| client.act::<FileInfo>("P.SLDPRT", "release"));
    assert!(error.contains("may have been stored"), "{error}");
}

#[test]
fn a_download_that_stops_ends() {
    let client = server(|mut stream| {
        take_request(&mut stream, Duration::ZERO);
        write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Length: 1000\r\n\r\nstart"
        )
        .unwrap();
        silence(stream);
    });
    gives_up(|| client.download("P.SLDPRT", 1, &mut Vec::new()));
}

#[test]
fn a_slow_download_may_take_as_long_as_it_needs() {
    let client = server(|mut stream| {
        take_request(&mut stream, Duration::ZERO);
        write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\n").unwrap();
        for _ in 0..10 {
            thread::sleep(SILENCE / 4);
            stream.write_all(b"x").unwrap();
        }
    });
    let start = Instant::now();
    let mut content = Vec::new();
    client.download("P.SLDPRT", 1, &mut content).unwrap();
    assert_eq!(content, b"xxxxxxxxxx");
    assert!(start.elapsed() > SILENCE * 2);
}

#[test]
fn a_slow_upload_may_take_as_long_as_it_needs() {
    let client = server(|mut stream| {
        take_request(&mut stream, SILENCE / 10);
        reply(&mut stream, &version());
    });
    let start = Instant::now();
    assert_eq!(upload(&client, 32).unwrap().number, 2);
    assert!(start.elapsed() > SILENCE * 2);
}

#[test]
fn a_large_upload_gets_longer_for_its_answer() {
    // The server stores and checks the file before it answers. 10 MB earns 2 seconds more.
    let client = server(|mut stream| {
        take_request(&mut stream, Duration::ZERO);
        thread::sleep(SILENCE * 2);
        reply(&mut stream, &version());
    });
    assert_eq!(upload(&client, 10).unwrap().number, 2);
}

#[test]
fn an_absent_server_is_noticed_soon() {
    // Nothing answers there: the address is reserved for documentation.
    let client = Client::new("http://203.0.113.1:7300", "key");
    let start = Instant::now();
    let error = gives_up(|| client.me());
    assert!(start.elapsed() < Duration::from_secs(8), "{error}");
    assert!(error.contains("can't be reached"), "{error}");
}

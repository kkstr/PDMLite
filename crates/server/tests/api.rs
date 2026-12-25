//! Talks to a real server over a real connection.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tempfile::TempDir;
use vault::{Actor, Checksum, Vault};

struct Server {
    dir: TempDir,
    address: SocketAddr,
    key: String,
    // Stops the server when the test ends.
    _runtime: tokio::runtime::Runtime,
}

fn actor(computer: &str) -> Actor {
    Actor {
        user: "k".into(),
        computer: computer.into(),
    }
}

fn start() -> Server {
    let dir = TempDir::new().unwrap();
    let root = dir.path().join("vault");
    let key = Vault::create(&root)
        .unwrap()
        .add_key(&actor("PC"), true)
        .unwrap();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let listener = runtime
        .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
        .unwrap();
    let address = listener.local_addr().unwrap();
    runtime.spawn(async move { axum::serve(listener, pdm_server::app(root)).await });
    Server {
        dir,
        address,
        key,
        _runtime: runtime,
    }
}

fn upload(header: Value, content: &[u8]) -> Vec<u8> {
    let mut body = header.to_string().into_bytes();
    body.push(b'\n');
    body.extend_from_slice(content);
    body
}

fn sum(content: &[u8]) -> String {
    Checksum::of(content).unwrap().0.to_string()
}

impl Server {
    fn root(&self) -> PathBuf {
        self.dir.path().join("vault")
    }

    fn vault(&self) -> Vault {
        Vault::open(&self.root()).unwrap()
    }

    fn send(&self, key: &str, method: &str, path: &str, body: &[u8]) -> (u16, Vec<u8>) {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .build()
            .into();
        let url = format!("http://{}{path}", self.address);
        let auth = format!("Bearer {key}");
        let mut response = match method {
            "GET" => agent.get(url).header("Authorization", auth).call(),
            "PUT" => agent.put(url).header("Authorization", auth).send(body),
            _ => agent.post(url).header("Authorization", auth).send(body),
        }
        .unwrap();
        let body = response
            .body_mut()
            .with_config()
            .limit(1 << 30)
            .read_to_vec();
        (response.status().as_u16(), body.unwrap())
    }

    fn json(&self, method: &str, path: &str, body: &[u8]) -> (u16, Value) {
        let (status, body) = self.send(&self.key, method, &format!("/api/v1{path}"), body);
        (status, serde_json::from_slice(&body).unwrap())
    }

    /// Sends exactly these bytes, then stops sending, and returns whatever comes back.
    fn raw(&self, request: &[u8]) -> Vec<u8> {
        let mut stream = TcpStream::connect(self.address).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        stream.write_all(request).unwrap();
        stream.shutdown(std::net::Shutdown::Write).unwrap();
        let mut reply = Vec::new();
        let _ = stream.read_to_end(&mut reply);
        reply
    }
}

#[test]
fn a_file_goes_there_and_back() {
    let s = start();
    let one: Vec<u8> = (0..5_000_000_u32).map(|i| (i / 7) as u8).collect();
    let header = json!({"checksum": sum(&one), "comment": "første"});
    let (status, version) = s.json("POST", "/files/Part%201.SLDPRT/add", &upload(header, &one));
    assert_eq!((status, &version["number"]), (200, &json!(1)), "{version}");

    assert_eq!(
        s.json("POST", "/files/part%201.sldprt/check-out", b"").0,
        200
    );
    let (_, file) = s.json("GET", "/files/Part%201.SLDPRT", b"");
    assert_eq!(file["checkout"]["computer"], "PC");
    // An empty file, whose upload is nothing but the header.
    let header = json!({"checksum": sum(b"")});
    assert_eq!(
        s.json(
            "POST",
            "/files/Part%201.SLDPRT/check-in",
            &upload(header, b"")
        )
        .0,
        200
    );

    let content = |n| {
        s.send(
            &s.key,
            "GET",
            &format!("/api/v1/files/Part%201.SLDPRT/versions/{n}/content"),
            b"",
        )
    };
    assert!(content(1) == (200, one));
    assert_eq!(content(2), (200, Vec::new()));
    let (_, versions) = s.json("GET", "/files/Part%201.SLDPRT/versions", b"");
    assert_eq!(versions[1]["comment"], "første");

    let header = json!({"checksum": sum(b"a"), "references": [{"name": "Part 1.SLDPRT", "version": 1, "quantity": 4}]});
    assert_eq!(
        s.json("POST", "/files/A.SLDASM/add", &upload(header, b"a"))
            .0,
        200
    );
    let used = json!([{"name": "Part 1.SLDPRT", "version": 1, "quantity": 4}]);
    assert_eq!(
        s.json("GET", "/files/A.SLDASM/versions/1/references", b"")
            .1,
        used
    );
    let (_, parents) = s.json("GET", "/files/Part%201.SLDPRT/versions/1/where-used", b"");
    assert_eq!(parents[0]["name"], "A.SLDASM");

    assert_eq!(s.json("POST", "/files/Part%201.SLDPRT/delete", b"").0, 409);
    assert_eq!(s.json("POST", "/files/A.SLDASM/delete", b"").0, 200);
    assert_eq!(
        s.json("GET", "/files?deleted=true", b"").1[0]["name"],
        "A.SLDASM"
    );
    assert_eq!(s.json("POST", "/files/A.SLDASM/recover", b"").0, 200);
    assert_eq!(
        s.json("GET", "/log?after=4", b"")
            .1
            .as_array()
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn only_working_keys_get_in() {
    let s = start();
    let reader = s.vault().add_key(&actor("AGENT"), false).unwrap();
    assert!(s.vault().add_key(&actor("AGENT"), true).is_err());
    let body = upload(json!({"checksum": sum(b"x")}), b"x");
    let paths = [
        ("GET", "/me"),
        ("GET", "/warnings"),
        ("GET", "/files"),
        ("GET", "/files/a"),
        ("GET", "/files/a/versions"),
        ("GET", "/files/a/versions/1/content"),
        ("GET", "/files/a/versions/1/references"),
        ("GET", "/files/a/versions/1/where-used"),
        ("GET", "/files/a/versions/1/card"),
        ("GET", "/files/a/revisions"),
        ("GET", "/files/a/used-by"),
        ("GET", "/log"),
        ("POST", "/relocate"),
        ("POST", "/files/a/move"),
        ("POST", "/files/a/release"),
        ("POST", "/files/a/new-revision"),
        ("POST", "/files/a/minor-edit"),
        ("POST", "/files/a/finish-minor-edit"),
        ("POST", "/files/a/retire"),
        ("POST", "/files/a/reinstate"),
        ("POST", "/files/a/add"),
        ("POST", "/files/a/check-out"),
        ("POST", "/files/a/check-in"),
        ("POST", "/files/a/undo-check-out"),
        ("POST", "/files/a/delete"),
        ("POST", "/files/a/recover"),
    ];
    assert_eq!(s.json("POST", "/files/a/add", &body).0, 200);
    for (method, path) in paths {
        let path = format!("/api/v1{path}");
        assert_eq!(s.send("pdm_wrong", method, &path, &body).0, 401, "{path}");
        let allowed = if method == "GET" { 200 } else { 403 };
        assert_eq!(s.send(&reader, method, &path, &body).0, allowed, "{path}");
    }
    assert_eq!(s.vault().log(0).unwrap().len(), 1);

    s.vault().revoke_key("AGENT").unwrap();
    assert_eq!(s.send(&reader, "GET", "/api/v1/files", b"").0, 401);
    assert_eq!(s.send("", "GET", "/health", b"").0, 200);
    // The key itself must not be anywhere in the vault.
    let stored = std::fs::read(s.root().join("vault.db")).unwrap();
    let stored = [
        stored,
        std::fs::read(s.root().join("vault.db-wal")).unwrap_or_default(),
    ]
    .concat();
    assert!(
        !stored
            .windows(s.key.len())
            .any(|bytes| bytes == s.key.as_bytes())
    );
}

#[test]
fn a_part_is_renamed_together_with_its_assembly() {
    let s = start();
    let add = |name: &str, header: Value, content: &[u8]| {
        let reply = s.json(
            "POST",
            &format!("/files/{name}/add"),
            &upload(header, content),
        );
        assert_eq!(reply.0, 200, "{}", reply.1);
    };
    add("P.SLDPRT", json!({"checksum": sum(b"p")}), b"p");
    let uses = json!([{"name": "P.SLDPRT", "quantity": 1}]);
    for name in ["A.SLDASM", "B.SLDASM"] {
        add(
            name,
            json!({"checksum": sum(b"old"), "references": uses}),
            b"old",
        );
    }
    let (_, users) = s.json("GET", "/files/P.SLDPRT/used-by", b"");
    assert_eq!(users[1]["name"], "B.SLDASM");

    let moves = json!([{"name": "P.SLDPRT", "new_name": "Ø 1.SLDPRT", "folder": "Jigs"}]);
    let (status, reply) = s.json(
        "POST",
        "/relocate",
        &upload(json!({"moves": moves, "updates": []}), b""),
    );
    assert_eq!(status, 409);
    let error = reply["error"].as_str().unwrap();
    assert!(error.contains("A.SLDASM, B.SLDASM"), "{error}");

    let updates = json!([
        {"name": "A.SLDASM", "version": 1, "checksum": sum(b"first"), "size": 5},
        {"name": "B.SLDASM", "version": 1, "checksum": sum(b"second one"), "size": 10},
    ]);
    let body = upload(
        json!({"moves": moves, "updates": updates}),
        b"firstsecond one",
    );
    let (status, reply) = s.json("POST", "/relocate", &body);
    assert_eq!(
        (status, &reply[0]["folder"]),
        (200, &json!("Jigs")),
        "{reply}"
    );
    let (_, content) = s.send(
        &s.key,
        "GET",
        "/api/v1/files/B.SLDASM/versions/2/content",
        b"",
    );
    assert_eq!(content, b"second one");
    // The old name still finds it, for whoever has an old link or an old copy.
    let (_, file) = s.json("GET", "/files/p.sldprt", b"");
    assert_eq!(file["name"], "Ø 1.SLDPRT");
    assert_eq!(s.json("POST", "/files/P.SLDPRT/check-out", b"").0, 409);
    assert_eq!(s.json("POST", "/relocate", b"not json").0, 400);
}

#[test]
fn a_key_cannot_use_another_computers_check_out() {
    let s = start();
    let laptop = s.vault().add_key(&actor("LAPTOP"), true).unwrap();
    let body = upload(json!({"checksum": sum(b"x")}), b"x");
    s.json("POST", "/files/a/add", &body);
    s.json("POST", "/files/a/check-out", b"");
    let send = |path: &str| {
        s.send(&laptop, "POST", &format!("/api/v1/files/a/{path}"), &body)
            .0
    };
    assert_eq!(send("check-in"), 409);
    assert_eq!(send("undo-check-out"), 409);
    assert_eq!(send("undo-check-out?force=true"), 200);
}

#[test]
fn bad_uploads_are_refused_and_store_nothing() {
    let s = start();
    let good = json!({"checksum": sum(b"x")});
    let bodies = [
        Vec::new(),
        b"no line break".to_vec(),
        b"not json\nx".to_vec(),
        upload(json!({"comment": "no checksum"}), b"x"),
        upload(json!({"checksum": "abc"}), b"x"),
        upload(json!({"checksum": sum(b"x"), "coment": "typo"}), b"x"),
        upload(good.clone(), b"y"),
        upload(good.clone(), b""),
    ];
    for body in bodies {
        let (status, reply) = s.json("POST", "/files/a/add", &body);
        assert_eq!(status, 400, "{reply}");
        assert!(reply["error"].is_string());
    }
    let (status, _) = s.json("POST", "/files/..%2Fa/add", &upload(good, b"x"));
    assert_eq!(status, 400);
    assert!(s.vault().files().unwrap().is_empty());
}

#[test]
fn a_dropped_upload_changes_nothing_and_can_be_retried() {
    let s = start();
    let content = vec![7; 1_000_000];
    let body = upload(json!({"checksum": sum(&content)}), &content);
    let request = format!(
        "POST /api/v1/files/a/add HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer {}\r\nContent-Length: {}\r\n\r\n",
        s.key,
        body.len()
    );
    let half = [request.as_bytes(), &body[..body.len() / 2]].concat();
    let reply = s.raw(&half);
    assert!(!reply.starts_with(b"HTTP/1.1 200"));
    // The server may notice slightly after the connection closes.
    let incoming = s.root().join("incoming");
    let start = Instant::now();
    while std::fs::read_dir(&incoming).unwrap().next().is_some() {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "the partial upload was kept"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(s.vault().files().unwrap().is_empty());

    assert_eq!(s.json("POST", "/files/a/add", &body).0, 200);
    // If only the reply was lost and the upload is sent again, there is still one version.
    assert_eq!(s.json("POST", "/files/a/add", &body).0, 409);
    s.json("POST", "/files/a/check-out", b"");
    assert_eq!(s.json("POST", "/files/a/check-in", &body).0, 200);
    assert_eq!(s.json("POST", "/files/a/check-in", &body).0, 409);
    assert_eq!(s.vault().history("a").unwrap().len(), 2);
}

#[test]
fn a_damaged_file_is_never_a_complete_download() {
    let s = start();
    let content = vec![7; 1_000_000];
    let checksum = sum(&content);
    s.json(
        "POST",
        "/files/a/add",
        &upload(json!({"checksum": checksum}), &content),
    );
    let object = s
        .root()
        .join("objects")
        .join(&checksum[..2])
        .join(&checksum);
    let request = format!(
        "GET /api/v1/files/a/versions/1/content HTTP/1.1\r\nHost: x\r\nConnection: close\r\nAuthorization: Bearer {}\r\n\r\n",
        s.key
    );
    let complete = |reply: &[u8]| {
        // The connection can be cut before even the headers are sent, which is no download either.
        let split = reply.windows(4).position(|w| w == b"\r\n\r\n");
        split.is_some_and(|at| reply.len() - at - 4 == content.len())
    };
    let get = || {
        let mut stream = TcpStream::connect(s.address).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        stream.write_all(request.as_bytes()).unwrap();
        let mut reply = Vec::new();
        let ended = stream.read_to_end(&mut reply);
        ended.is_ok() && complete(&reply)
    };
    assert!(get());
    std::fs::write(&object, vec![8; 1_000_000]).unwrap();
    assert!(
        !get(),
        "damaged content of the right length was sent in full"
    );
    std::fs::remove_file(&object).unwrap();
    assert!(!get());
}

/// Replacing a version keeps its number, so the number alone can't tell that what was made from it
/// is old by now.
#[test]
fn what_was_made_from_replaced_content_is_refused() {
    let s = start();
    let laptop = s.vault().add_key(&actor("LAPTOP"), true).unwrap();
    let replace = |name: &str, version: u32, content: &[u8], uses: Value| {
        let path = format!("/api/v1/files/{name}");
        let out = s.send(&laptop, "POST", &format!("{path}/check-out"), b"");
        assert_eq!(out.0, 200);
        let header = json!({"checksum": sum(content), "version": version, "references": uses});
        let body = upload(header, content);
        let (status, reply) = s.send(&laptop, "POST", &format!("{path}/overwrite"), &body);
        assert_eq!(status, 200, "{}", String::from_utf8_lossy(&reply));
    };
    let latest = |name: &str| {
        let file = s.json("GET", &format!("/files/{name}"), b"").1;
        (
            file["latest_version"].clone(),
            file["latest_checksum"].clone(),
        )
    };
    let uses = json!([{"name": "P.SLDPRT", "quantity": 1}]);
    s.json(
        "POST",
        "/files/P.SLDPRT/add",
        &upload(json!({"checksum": sum(b"p")}), b"p"),
    );
    let header = json!({"checksum": sum(b"asm"), "references": uses});
    s.json("POST", "/files/A.SLDASM/add", &upload(header, b"asm"));
    replace("A.SLDASM", 1, b"asm, better", uses);

    let rename = |made_from: Value| {
        let mut change = json!({
            "moves": [{"name": "P.SLDPRT", "new_name": "Q.SLDPRT", "folder": ""}],
            "updates": [{"name": "A.SLDASM", "version": 1, "checksum": sum(b"new"), "size": 3}],
        });
        if !made_from.is_null() {
            change["updates"][0]["made_from"] = made_from;
        }
        s.json("POST", "/relocate", &upload(change, b"new"))
    };
    let (status, reply) = rename(json!(sum(b"asm")));
    assert_eq!(status, 409, "{reply}");
    assert!(
        reply["error"].as_str().unwrap().contains("meanwhile"),
        "{reply}"
    );
    assert_eq!(latest("A.SLDASM"), (json!(1), json!(sum(b"asm, better"))));
    assert_eq!(rename(json!("nonsense")).0, 400);
    let (status, reply) = rename(json!(sum(b"asm, better")));
    assert_eq!(status, 200, "{reply}");
    assert_eq!(latest("A.SLDASM"), (json!(2), json!(sum(b"new"))));

    // A program from before this says nothing, and is believed.
    s.json(
        "POST",
        "/files/R.SLDPRT/add",
        &upload(json!({"checksum": sum(b"r")}), b"r"),
    );
    let header =
        json!({"checksum": sum(b"b"), "references": [{"name": "R.SLDPRT", "quantity": 1}]});
    s.json("POST", "/files/B.SLDASM/add", &upload(header, b"b"));
    let change = json!({
        "moves": [{"name": "R.SLDPRT", "new_name": "S.SLDPRT", "folder": ""}],
        "updates": [{"name": "B.SLDASM", "version": 1, "checksum": sum(b"b2"), "size": 2}],
    });
    assert_eq!(s.json("POST", "/relocate", &upload(change, b"b2")).0, 200);

    // The same for a release that brings content, straight from Minor Edit.
    let step = |key: &str, values: Value| {
        let workflow = s.json("GET", "/workflow", b"").1;
        let all = workflow["transitions"].as_array().unwrap();
        let id = all.iter().find(|t| t["key"] == key).unwrap()["id"].clone();
        let request = json!({"transition": id, "values": values}).to_string();
        let (status, reply) = s.json("POST", "/files/Q.SLDPRT/transition", request.as_bytes());
        assert_eq!(status, 200, "{reply}");
    };
    step("check", signed("Checked"));
    step("approve", signed("Approved"));
    step("release", json!({}));
    step("minor-edit", json!({}));
    s.json("POST", "/files/Q.SLDPRT/check-out", b"");
    let fix = upload(json!({"checksum": sum(b"fix"), "references": []}), b"fix");
    assert_eq!(s.json("POST", "/files/Q.SLDPRT/check-in", &fix).0, 200);
    replace("Q.SLDPRT", 2, b"fix, better", json!([]));
    let workflow = s.vault().workflow().unwrap();
    let finish = workflow
        .transitions
        .iter()
        .find(|t| t.key == "finish-minor-edit");
    let release = |made_from: &[u8]| {
        let header = json!({
            "transition": finish.unwrap().id, "files": ["Q.SLDPRT"], "values": signed("Checked"),
            "updates": [{"name": "Q.SLDPRT", "version": 2, "made_from": sum(made_from),
                         "checksum": sum(b"signed"), "size": 6}],
        });
        s.json(
            "POST",
            "/transition-with-content",
            &upload(header, b"signed"),
        )
    };
    let (status, reply) = release(b"fix");
    assert_eq!(status, 409, "{reply}");
    assert!(
        reply["error"]
            .as_str()
            .unwrap()
            .contains("replaced meanwhile"),
        "{reply}"
    );
    assert_eq!(latest("Q.SLDPRT"), (json!(2), json!(sum(b"fix, better"))));
    let (status, reply) = release(b"fix, better");
    assert_eq!(status, 200, "{reply}");
}

/// The values that checking or approving asks for.
fn signed(step: &str) -> Value {
    let mut values = serde_json::Map::new();
    values.insert(format!("{step} By"), json!("ab"));
    values.insert(format!("{step} Date"), json!("2026-01-02"));
    values.into()
}

#[test]
fn workflow_and_cards_work_over_the_network() {
    let s = start();
    let header = json!({"checksum": sum(b"p"), "card": {"Material": "S355"}});
    s.json("POST", "/files/P.SLDPRT/add", &upload(header, b"p"));
    let bad = json!({"checksum": sum(b"p"), "card": {"Revision": "9"}});
    assert_eq!(
        s.json("POST", "/files/Q.SLDPRT/add", &upload(bad, b"p")).0,
        400
    );
    let state = |action: &str| {
        let (status, file) = s.json("POST", &format!("/files/P.SLDPRT/{action}"), b"");
        (
            status,
            file["state"].as_str().unwrap_or_default().to_owned(),
        )
    };
    // It has to be checked and approved first.
    assert_eq!(state("release").0, 409);
    for (key, step) in [("check", "Checked"), ("approve", "Approved")] {
        let (_, usable) = s.json("GET", "/files/P.SLDPRT/transitions", b"");
        let usable = usable.as_array().unwrap();
        let id = usable.iter().find(|t| t["key"] == key).unwrap()["id"].clone();
        let body = json!({"transition": id, "values": signed(step)}).to_string();
        let (status, file) = s.json("POST", "/files/P.SLDPRT/transition", body.as_bytes());
        assert_eq!(status, 200, "{file}");
        // A program from before these states takes them for Released.
        assert_eq!(
            (&file["state"], &file["state_key"]),
            (&json!("released"), &json!(step.to_lowercase()))
        );
    }
    assert_eq!(state("release"), (200, "released".into()));
    assert_eq!(state("release").0, 409);
    assert_eq!(state("minor-edit"), (200, "minor_edit".into()));
    assert_eq!(state("finish-minor-edit").0, 400);
    let body = json!({"values": signed("Checked")}).to_string();
    let (status, file) = s.json("POST", "/files/P.SLDPRT/finish-minor-edit", body.as_bytes());
    assert_eq!((status, &file["state"]), (200, &json!("released")));
    assert_eq!(state("retire"), (200, "obsolete".into()));
    assert_eq!(state("reinstate"), (200, "released".into()));
    assert_eq!(state("new-revision"), (200, "in_work".into()));

    let (_, card) = s.json("GET", "/files/P.SLDPRT/versions/1/card", b"");
    assert_eq!(card["fields"]["Material"], "S355");
    assert_eq!(
        (&card["part_number"], &card["released"]["revision"]),
        (&json!("P-00001"), &json!(0))
    );
    assert_eq!(
        s.json("GET", "/files/P.SLDPRT/revisions", b"")
            .1
            .as_array()
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn the_web_page_is_served_but_the_vault_behind_it_needs_a_key() {
    let s = start();
    for (path, kind) in [
        ("/", "text/html"),
        ("/app.js", "text/javascript"),
        ("/style.css", "text/css"),
    ] {
        let reply = ureq::get(format!("http://{}{path}", s.address))
            .call()
            .unwrap();
        let header = |name| {
            reply
                .headers()
                .get(name)
                .unwrap()
                .to_str()
                .unwrap()
                .to_owned()
        };
        assert!(header("content-type").starts_with(kind));
        assert!(header("content-security-policy").contains("default-src 'none'"));
    }
    let body = upload(
        json!({"checksum": sum(b"x"), "card": {"Material": "St\u{e5}l"}}),
        b"x",
    );
    s.json("POST", "/files/a/add", &body);
    assert_eq!(
        s.json("GET", "/files?search=ST%C3%85L", b"").1[0]["name"],
        "a"
    );
    assert_eq!(s.send("", "GET", "/api/v1/files?search=x", b"").0, 401);
}

#[test]
fn a_failed_backup_is_reported() {
    let s = start();
    assert_eq!(s.json("GET", "/warnings", b"").1, json!([]));
    let record = |job, error| {
        vault::jobs::record(&s.root(), job, jiff::Timestamp::now(), error).unwrap();
    };
    record("verify", None);
    record("backup", None);
    assert_eq!(s.json("GET", "/warnings", b"").1, json!([]));
    record("backup", Some("the drive is full".into()));
    let (_, warnings) = s.json("GET", "/warnings", b"");
    assert_eq!(
        warnings,
        json!(["The last backup failed: the drive is full"])
    );
}

/// Made as the test runs, so that no password is ever written down.
fn a_password() -> String {
    Checksum::of(format!("{:?}{}", Instant::now(), std::process::id()).as_bytes())
        .unwrap()
        .0
        .to_string()[..20]
        .to_owned()
}

impl Server {
    fn sign_in(&self, request: &Value) -> (u16, Value) {
        let (status, body) = self.send(
            "",
            "POST",
            "/api/v1/sign-in",
            request.to_string().as_bytes(),
        );
        (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
    }
}

fn request(username: &str, password: &str, computer: &str, read_only: bool) -> Value {
    json!({"username": username, "password": password, "computer": computer, "read_only": read_only})
}

/// Every request there is, apart from signing in, and whether it changes anything.
const ROUTES: [(&str, &str); 27] = [
    ("GET", "/me"),
    ("GET", "/warnings"),
    ("GET", "/files"),
    ("GET", "/files/A"),
    ("GET", "/files/A/versions"),
    ("GET", "/files/A/versions/1/content"),
    ("GET", "/files/A/versions/1/references"),
    ("GET", "/files/A/versions/1/where-used"),
    ("GET", "/files/A/versions/1/card"),
    ("GET", "/files/A/revisions"),
    ("GET", "/files/A/used-by"),
    ("GET", "/log"),
    ("POST", "/files/A/add"),
    ("POST", "/files/A/check-out"),
    ("POST", "/files/A/check-in"),
    ("POST", "/files/A/undo-check-out"),
    ("POST", "/files/A/delete"),
    ("POST", "/files/A/recover"),
    ("POST", "/files/A/move"),
    ("POST", "/files/A/release"),
    ("POST", "/files/A/new-revision"),
    ("POST", "/files/A/minor-edit"),
    ("POST", "/files/A/finish-minor-edit"),
    ("POST", "/files/A/retire"),
    ("POST", "/files/A/reinstate"),
    ("POST", "/relocate"),
    ("POST", "/sign-out"),
];

#[test]
fn only_signing_in_needs_no_key_and_only_reading_is_read_only() {
    let s = start();
    let password = a_password();
    s.vault().set_password("k", &password).unwrap();
    let (status, reader) = s.sign_in(&request("k", &password, "web-1", true));
    assert_eq!(status, 200, "{reader}");
    let reader = reader["key"].as_str().unwrap();
    for (method, path) in ROUTES {
        let url = format!("/api/v1{path}");
        for key in ["", "pdm_wrong"] {
            assert_eq!(s.send(key, method, &url, b"").0, 401, "{method} {path}");
        }
        if method == "POST" && path != "/sign-out" {
            assert_eq!(s.send(reader, method, &url, b"").0, 403, "{path}");
        }
    }
    // Signing out is the one thing a read-only key may post, and only for itself.
    let (status, body) = s.send(reader, "POST", "/api/v1/sign-out", b"");
    assert_eq!((status, &body[..]), (200, &br#"{"revoked":true}"#[..]));
    assert_eq!(s.send(reader, "GET", "/api/v1/me", b"").0, 401);
    // A key made by hand stays, whoever asks.
    let (status, body) = s.send(&s.key, "POST", "/api/v1/sign-out", b"");
    assert_eq!((status, &body[..]), (200, &br#"{"revoked":false}"#[..]));
    assert_eq!(s.json("GET", "/me", b"").0, 200);
}

#[test]
fn signing_in_gives_a_key_and_says_little_when_refused() {
    let s = start();
    let password = a_password();
    let before = s.sign_in(&request("k", &password, "LAPTOP", false));
    assert_eq!(before.0, 403, "{}", before.1);
    s.vault().set_password("k", &password).unwrap();
    let wrong_password = s.sign_in(&request("k", "not this one", "LAPTOP", false));
    let wrong_name = s.sign_in(&request("x", &password, "LAPTOP", false));
    assert_eq!(wrong_password, before);
    assert_eq!(wrong_name, before);

    let (status, reply) = s.sign_in(&request("k", &password, "LAPTOP", false));
    assert_eq!(status, 200, "{reply}");
    assert_eq!(
        (&reply["user"], &reply["computer"]),
        (&json!("k"), &json!("LAPTOP"))
    );
    let key = reply["key"].as_str().unwrap();
    assert_eq!(s.send(key, "GET", "/api/v1/me", b"").0, 200);
    // The key made with key-add for "PC" is not to be replaced.
    let (status, reply) = s.sign_in(&request("k", &password, "PC", false));
    assert_eq!(status, 409, "{reply}");
    assert!(reply["error"].as_str().unwrap().contains("key-revoke"));

    // A request that is not right is never quoted back.
    for bad in [
        json!({"username": "k", "password": 12345678, "computer": "c", "read_only": false}),
        json!({"username": "k", "secretword": password}),
        json!(password),
    ] {
        let (status, reply) = s.sign_in(&bad);
        assert_eq!(status, 400, "{reply}");
        assert_eq!(reply["error"], "the sign-in request is not right");
    }
    let long = request("k", &"x".repeat(5000), "c", false);
    assert_eq!(s.sign_in(&long).0, 413);
}

#[test]
fn guessing_is_slowed_down_for_everyone_and_not_for_long() {
    let s = start();
    let password = a_password();
    s.vault().set_password("k", &password).unwrap();
    let wrong = request("k", "not this one", "LAPTOP", false);
    let right = request("k", &password, "LAPTOP", false);
    for _ in 0..5 {
        assert_eq!(s.sign_in(&wrong).0, 403);
    }
    let (status, reply) = s.sign_in(&right);
    assert_eq!(status, 429, "{reply}");
    assert!(
        reply["error"]
            .as_str()
            .unwrap()
            .contains("try again in 1 s")
    );
    // Keys work all the while.
    assert_eq!(s.json("GET", "/me", b"").0, 200);
    std::thread::sleep(Duration::from_millis(1100));
    assert_eq!(s.sign_in(&right).0, 200);
    // Which starts the count again.
    assert_eq!(s.sign_in(&wrong).0, 403);
    assert_eq!(s.sign_in(&right).0, 200);
}

#[test]
fn only_one_password_is_checked_at_a_time() {
    let s = start();
    s.vault().set_password("k", &a_password()).unwrap();
    let wrong = request("k", "not this one", "LAPTOP", false);
    let statuses: Vec<u16> = std::thread::scope(|scope| {
        let attempts: Vec<_> = (0..20)
            .map(|_| scope.spawn(|| s.sign_in(&wrong).0))
            .collect();
        attempts.into_iter().map(|a| a.join().unwrap()).collect()
    });
    // However many come at once, no more than the free ones are looked at.
    let checked = statuses.iter().filter(|&&status| status == 403).count();
    assert!((1..=5).contains(&checked), "{statuses:?}");
    assert!(
        statuses
            .iter()
            .all(|&status| status == 403 || status == 429)
    );
}

#[test]
fn health_says_when_nothing_can_be_stored() {
    let health = |s: &Server| {
        let (status, body) = s.send("", "GET", "/health", b"");
        (status, String::from_utf8(body).unwrap())
    };
    let s = start();
    assert_eq!(health(&s), (200, "ok".to_owned()));
    // Nothing is left behind by the look.
    let incoming = s.root().join("incoming");
    assert_eq!(std::fs::read_dir(&incoming).unwrap().count(), 0);

    // A file where uploads should arrive: the database still opens, and nothing can be stored.
    let s = start();
    let incoming = s.root().join("incoming");
    std::fs::remove_dir(&incoming).unwrap();
    std::fs::write(&incoming, "in the way").unwrap();
    let (status, body) = health(&s);
    assert_eq!(status, 503, "{body}");
    assert!(
        body.contains("can't store") && !body.contains("incoming"),
        "{body}"
    );
}

/// A program from before these states is told that such a file is released. Whatever it then
/// offers on it is refused, with a message that names the real state. These are its requests.
#[test]
fn an_older_program_is_refused_by_name_on_a_checked_or_approved_file() {
    let s = start();
    let header = json!({"checksum": sum(b"p")});
    s.json("POST", "/files/P.SLDPRT/add", &upload(header, b"p"));
    for (key, step, name) in [
        ("check", "Checked", "Checked"),
        ("approve", "Approved", "Approved"),
    ] {
        let (_, usable) = s.json("GET", "/files/P.SLDPRT/transitions", b"");
        let usable = usable.as_array().unwrap();
        let id = usable.iter().find(|t| t["key"] == key).unwrap()["id"].clone();
        let body = json!({"transition": id, "values": signed(step)}).to_string();
        let (status, reply) = s.json("POST", "/files/P.SLDPRT/transition", body.as_bytes());
        assert_eq!(status, 200, "{reply}");

        let (_, file) = s.json("GET", "/files/P.SLDPRT", b"");
        assert_eq!(file["state"], "released");
        for request in ["new-revision", "minor-edit", "retire", "check-out"] {
            let (status, reply) = s.json("POST", &format!("/files/P.SLDPRT/{request}"), b"");
            assert_eq!(status, 409, "{request}: {reply}");
            let error = reply["error"].as_str().unwrap();
            assert!(error.contains(name), "{request}: {error}");
            assert!(!error.contains("Released"), "{request}: {error}");
        }
        let (_, after) = s.json("GET", "/files/P.SLDPRT", b"");
        assert_eq!(after, file);
    }
}

#[test]
fn a_release_can_bring_new_content_over_the_network() {
    let s = start();
    s.json(
        "POST",
        "/files/P.SLDPRT/add",
        &upload(json!({"checksum": sum(b"p")}), b"p"),
    );
    let mut release = Value::Null;
    for (key, step) in [("check", "Checked"), ("approve", "Approved")] {
        let (_, usable) = s.json("GET", "/files/P.SLDPRT/transitions", b"");
        let usable = usable.as_array().unwrap();
        let id = usable.iter().find(|t| t["key"] == key).unwrap()["id"].clone();
        let body = json!({"transition": id, "values": signed(step)}).to_string();
        s.json("POST", "/files/P.SLDPRT/transition", body.as_bytes());
        let (_, usable) = s.json("GET", "/files/P.SLDPRT/transitions", b"");
        let usable = usable.as_array().unwrap();
        if let Some(found) = usable.iter().find(|t| t["key"] == "release") {
            release = found["id"].clone();
        }
    }
    let header = json!({"transition": release, "files": ["P.SLDPRT"], "updates": [{
        "name": "P.SLDPRT", "version": 1, "checksum": sum(b"signed"), "size": 6,
        "written": {"Checked By": "AB", "Revision": "0"},
        "configurations": {"Default": {}}, "active_configuration": "Default",
    }]});
    let path = "/transition-with-content";
    let (status, reply) = s.json("POST", path, &upload(header.clone(), b"forged"));
    assert_eq!(status, 400, "{reply}");
    let (status, files) = s.json("POST", path, &upload(header, b"signed"));
    assert_eq!(status, 200, "{files}");
    assert_eq!(
        (&files[0]["state"], &files[0]["latest_version"]),
        (&json!("released"), &json!(2))
    );
}

#[test]
fn a_job_is_taken_done_and_fetched_over_the_network() {
    let s = start();
    let (_, mut workflow) = s.json("GET", "/workflow", b"");
    for transition in workflow["transitions"].as_array_mut().unwrap() {
        if transition["key"] == "check" {
            transition["actions"] = json!([{"name": "STEP", "kind": "step"}]);
        }
    }
    let input = serde_json::from_value(workflow).unwrap();
    s.vault().set_workflow(&actor("PC"), &input).unwrap();
    let header = json!({"checksum": sum(b"p")});
    s.json("POST", "/files/P.SLDPRT/add", &upload(header, b"p"));
    let (_, usable) = s.json("GET", "/files/P.SLDPRT/transitions", b"");
    let id = usable[0]["id"].clone();
    let body = json!({"transition": id, "values": signed("Checked")}).to_string();
    s.json("POST", "/files/P.SLDPRT/transition", body.as_bytes());

    let (_, jobs) = s.json("GET", "/jobs?state=waiting", b"");
    assert_eq!(jobs[0]["action"]["kind"], "step", "{jobs}");
    let job = jobs[0]["id"].as_i64().unwrap();
    let (status, taken) = s.json("POST", &format!("/jobs/{job}/take"), b"");
    assert_eq!(
        (status, &taken["state"]),
        (200, &json!("running")),
        "{taken}"
    );
    let renew = format!("/jobs/{job}/renew");
    let (status, renewed) = s.json("POST", &renew, b"");
    assert_eq!(
        (status, &renewed["attempts"]),
        (200, &json!(1)),
        "{renewed}"
    );
    let header = json!({"name": "P_R0.step", "checksum": sum(b"solid")});
    let done = format!("/jobs/{job}/done");
    let (status, export) = s.json("POST", &done, &upload(header, b"solid"));
    assert_eq!(status, 200, "{export}");
    let (_, exports) = s.json("GET", "/files/P.SLDPRT/exports", b"");
    assert_eq!(exports[0]["name"], "P_R0.step");
    let path = format!("/api/v1/exports/{}/content", export["id"]);
    let (status, content) = s.send(&s.key, "GET", &path, b"");
    assert_eq!((status, content.as_slice()), (200, &b"solid"[..]));
}

#[test]
fn a_file_put_in_from_file_explorer_is_marked_as_unread() {
    let server = start();
    let content = b"dropped";
    let header = json!({"checksum": sum(content), "folder": "Projects"});
    let (status, version) = server.json(
        "POST",
        "/files/A.SLDPRT/add-dropped",
        &upload(header, content),
    );
    assert_eq!(status, 200, "{version}");
    assert_eq!(version["unread"], true);
    for path in ["/files/A.SLDPRT", "/files/A.SLDPRT/versions/1/card"] {
        assert_eq!(server.json("GET", path, b"").1["unread"], true, "{path}");
    }

    let header = json!({"checksum": sum(content), "folder": "Other"});
    let (status, said) = server.json(
        "POST",
        "/files/a.sldprt/add-dropped",
        &upload(header, content),
    );
    assert_eq!(status, 409);
    assert!(said["error"].as_str().unwrap().contains("in Projects"));

    let (_, usable) = server.json("GET", "/files/A.SLDPRT/transitions", b"");
    let listed = usable
        .as_array()
        .or(usable["transitions"].as_array())
        .unwrap();
    let check = listed.iter().find(|t| t["key"] == "check").unwrap();
    let body = json!({"transition": check["id"], "values": signed("Checked")}).to_string();
    let (status, said) = server.json("POST", "/files/A.SLDPRT/transition", body.as_bytes());
    assert_eq!(status, 409, "{said}");
    assert!(said["error"].as_str().unwrap().contains("check it in once"));

    // A half upload stores nothing.
    let header = json!({"checksum": sum(content)});
    let (status, _) = server.json(
        "POST",
        "/files/B.SLDPRT/add-dropped",
        &upload(header, b"drop"),
    );
    assert_ne!(status, 200);
    assert_eq!(server.json("GET", "/files/B.SLDPRT", b"").0, 404);
}

#[test]
fn a_failed_damage_check_shows_without_a_key_and_says_nothing_more() {
    let s = start();
    let health = || {
        let (status, body) = s.send("", "GET", "/health/jobs", b"");
        (status, String::from_utf8(body).unwrap())
    };
    assert_eq!(health(), (200, "ok".to_owned()));
    let failed = Some("objects/ab is damaged".to_owned());
    vault::jobs::record(&s.root(), "verify", jiff::Timestamp::now(), failed).unwrap();
    let (status, body) = health();
    assert_eq!(status, 503);
    assert!(
        !body.contains("damaged") && !body.contains("objects"),
        "{body}"
    );
}

#[test]
fn a_vault_that_is_gone_is_said_without_its_path() {
    let s = start();
    let root = s.root().to_path_buf();
    std::fs::rename(root.join("vault.db"), root.join("elsewhere.db")).unwrap();
    for path in ["/health", "/api/v1/files"] {
        let (status, body) = s.send("not-a-key", "GET", path, b"");
        let body = String::from_utf8(body).unwrap();
        assert_eq!(status, 503, "{path}: {body}");
        assert!(
            !body.contains('/') && !body.contains('\\'),
            "{path}: {body}"
        );
    }
}

#[test]
fn the_latest_version_is_replaced_only_when_asked_for() {
    let s = start();
    let add = upload(json!({"checksum": sum(b"one")}), b"one");
    assert_eq!(s.json("POST", "/files/P.SLDPRT/add", &add).0, 200);
    let path = "/files/P.SLDPRT/overwrite";
    let possible = json!({"version": 1, "reason": null});
    assert_eq!(s.json("GET", path, b""), (200, possible));
    assert_eq!(s.json("GET", "/files/Q.SLDPRT/overwrite", b"").0, 404);

    let two = |more: Value| {
        let mut header = json!({"checksum": sum(b"two"), "comment": "better", "references": []});
        header
            .as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        upload(header, b"two")
    };
    let refused = |path: &str, body: &[u8], status: u16, words: &str| {
        let (found, said) = s.json("POST", path, body);
        assert_eq!(found, status, "{said}");
        assert!(said["error"].as_str().unwrap().contains(words), "{said}");
        let versions = s.json("GET", "/files/P.SLDPRT/versions", b"").1;
        assert_eq!(versions.as_array().unwrap().len(), 1);
        assert_eq!(versions[0]["checksum"], sum(b"one"));
    };
    let right = two(json!({"version": 1}));
    refused(path, &right, 409, "not checked out");
    s.json("POST", "/files/P.SLDPRT/check-out", b"");
    refused(path, &two(json!({})), 400, "which version");
    refused(path, &two(json!({"version": 2})), 409, "the latest is 1");
    // Nothing is added by a request that means to replace, or the other way round.
    refused("/files/P.SLDPRT/check-in", &right, 400, "only replaced by");
    refused(
        path,
        &upload(json!({"checksum": sum(b"two"), "version": 1}), b"tw"),
        400,
        "",
    );
    let laptop = s.vault().add_key(&actor("LAPTOP"), true).unwrap();
    let elsewhere = s.send(&laptop, "POST", &format!("/api/v1{path}"), &right);
    assert_eq!(elsewhere.0, 409);

    let (status, version) = s.json("POST", path, &right);
    assert_eq!((status, &version["number"]), (200, &json!(1)), "{version}");
    let versions = s.json("GET", "/files/P.SLDPRT/versions", b"").1;
    assert_eq!(versions.as_array().unwrap().len(), 1);
    assert_eq!(versions[0]["overwritten"][0]["checksum"], sum(b"one"));
    let file = s.json("GET", "/files/P.SLDPRT", b"").1;
    assert_eq!(file["latest_checksum"], sum(b"two"));
    assert_eq!(file["checkout"], Value::Null);
    let content = "/api/v1/files/P.SLDPRT/versions/1/content";
    assert_eq!(s.send(&s.key, "GET", content, b"").1, b"two");

    let header = json!({"checksum": sum(b"asm"),
        "references": [{"name": "P.SLDPRT", "quantity": 1}]});
    s.json("POST", "/files/A.SLDASM/add", &upload(header, b"asm"));
    let (_, answer) = s.json("GET", path, b"");
    assert!(
        answer["reason"].as_str().unwrap().contains("A.SLDASM"),
        "{answer}"
    );
}

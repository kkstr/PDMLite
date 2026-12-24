//! `pdm-helper api` and `session`, run the way the administration window runs them.

use std::io::Write;
use std::process::{Command, Stdio};

use serde_json::{Value, json};
use tempfile::TempDir;
use vault::{Actor, Vault};

struct Setup {
    dir: TempDir,
    server: String,
    key: String,
    _runtime: tokio::runtime::Runtime,
}

fn start() -> Setup {
    let dir = TempDir::new().unwrap();
    let root = dir.path().join("vault");
    Vault::create(&root).unwrap();
    let key = Vault::open(&root)
        .unwrap()
        .add_key(
            &Actor {
                user: "k".into(),
                computer: "PC".into(),
            },
            true,
        )
        .unwrap();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let listener = runtime
        .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
        .unwrap();
    let server = format!("http://{}", listener.local_addr().unwrap());
    let app = pdm_server::app(root);
    runtime.spawn(async move { axum::serve(listener, app).await });
    Setup {
        dir,
        server,
        key,
        _runtime: runtime,
    }
}

impl Setup {
    fn connect(&self, server: &str, key: &str) {
        let settings =
            json!({ "server": server, "key": key, "folder": self.dir.path().join("files") });
        std::fs::write(self.dir.path().join("helper.json"), settings.to_string()).unwrap();
    }

    fn run(&self, command: &str, input: &str) -> Value {
        let mut child = Command::new(env!("CARGO_BIN_EXE_pdm-helper"))
            .env("PDM_HELPER_SETTINGS", self.dir.path().join("helper.json"))
            .arg(command)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
        let output = child.wait_with_output().unwrap();
        let text = String::from_utf8(output.stdout).unwrap();
        assert!(!text.contains(&self.key), "the key was printed");
        serde_json::from_str(&text).unwrap()
    }

    fn api(&self, method: &str, path: &str) -> Value {
        self.run(
            "api",
            &json!({ "method": method, "path": path }).to_string(),
        )
    }
}

#[test]
fn says_who_is_signed_in_without_the_key() {
    let s = start();
    let nobody = s.run("session", "");
    assert_eq!(nobody["ok"]["signed_in"], false, "{nobody}");
    s.connect(&s.server, &s.key);
    let session = s.run("session", "");
    assert_eq!(session["ok"]["signed_in"], true, "{session}");
    assert_eq!(session["ok"]["reachable"], true);
    assert_eq!(session["ok"]["user"], "k");
    assert_eq!(session["ok"]["server"], s.server.as_str());
    s.connect(&s.server, "not a key");
    assert_eq!(s.run("session", "")["ok"]["signed_in"], false);
    // Nothing listens on port 9.
    s.connect("http://127.0.0.1:9", &s.key);
    let session = s.run("session", "");
    assert_eq!(session["ok"]["reachable"], false, "{session}");
}

#[test]
fn passes_on_what_the_server_says_and_why_not() {
    let s = start();
    let signed_out = s.api("GET", "/variables");
    assert_eq!(signed_out["signed_out"], true, "{signed_out}");

    s.connect(&s.server, &s.key);
    let variables = s.api("GET", "/variables");
    assert!(variables["ok"].is_array(), "{variables}");
    // A key from pdm key-add belongs to no user, so it never administers.
    let refused = s.api("GET", "/admin/users");
    assert_eq!(refused["status"], 403, "{refused}");
    assert!(!refused["error"].as_str().unwrap().is_empty());
    assert_eq!(refused.get("signed_out"), None);
    let other = s.api("GET", "/files");
    assert!(
        other.get("ok").is_none() && other.get("status").is_none(),
        "{other}"
    );

    s.connect(&s.server, "not a key");
    let refused = s.api("GET", "/variables");
    assert_eq!(refused["status"], 401, "{refused}");
    assert_eq!(refused["signed_out"], true);

    s.connect("http://127.0.0.1:9", &s.key);
    let gone = s.api("GET", "/variables");
    assert!(gone["error"].as_str().unwrap().contains("can't be reached"));
    assert_eq!(gone.get("status"), None);

    // What can't be read is not quoted back, because it may hold a password.
    let garbled = s.run("api", r#"{"method":"POST","path":"/me/password","body":"#);
    assert_eq!(garbled["error"], "the request made no sense", "{garbled}");
}

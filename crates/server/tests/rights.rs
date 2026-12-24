//! What each request needs. A request that is added has to be written down here as well, with what
//! it needs, or these tests fail.

use std::net::SocketAddr;
use std::path::PathBuf;

use pdm_server::Needs;
use pdm_server::Needs::{Key, Right as R, Writer};
use serde_json::{Value, json};
use tempfile::TempDir;
use vault::Right::{Admin, Delete, Edit, Folders, Rename, View};
use vault::{Actor, GroupInput, NewUser, Right, Vault};

const ROUTES: &[(&str, &str, Needs)] = &[
    ("GET", "/me", Key),
    ("POST", "/me/password", Writer),
    ("POST", "/sign-out", Key),
    ("GET", "/warnings", R(View)),
    ("GET", "/files", R(View)),
    ("GET", "/files/{name}", R(View)),
    ("GET", "/files/{name}/versions", R(View)),
    ("GET", "/files/{name}/versions/{number}/content", R(View)),
    ("GET", "/files/{name}/exports", R(View)),
    ("GET", "/exports/{id}/content", R(View)),
    ("GET", "/jobs", R(Edit)),
    ("POST", "/jobs/{id}/take", R(Edit)),
    ("POST", "/jobs/{id}/renew", R(Edit)),
    ("POST", "/jobs/{id}/give-back", R(Edit)),
    ("POST", "/jobs/{id}/done", R(Edit)),
    ("POST", "/jobs/{id}/skipped", R(Edit)),
    ("POST", "/jobs/{id}/failed", R(Edit)),
    ("POST", "/jobs/{id}/again", R(Admin)),
    ("GET", "/files/{name}/versions/{number}/references", R(View)),
    ("GET", "/files/{name}/versions/{number}/where-used", R(View)),
    ("GET", "/files/{name}/versions/{number}/card", R(View)),
    ("GET", "/files/{name}/revisions", R(View)),
    ("GET", "/files/{name}/used-by", R(View)),
    ("GET", "/log", R(View)),
    ("POST", "/files/{name}/add", R(Edit)),
    ("POST", "/files/{name}/check-out", R(Edit)),
    ("POST", "/files/{name}/check-in", R(Edit)),
    ("GET", "/files/{name}/overwrite", R(View)),
    ("POST", "/files/{name}/overwrite", R(Edit)),
    ("POST", "/files/{name}/add-dropped", R(Edit)),
    ("POST", "/files/{name}/undo-check-out", R(Edit)),
    ("POST", "/files/{name}/delete", R(Delete)),
    ("POST", "/files/{name}/recover", R(Delete)),
    ("POST", "/files/{name}/move", R(Rename)),
    ("POST", "/relocate", R(Rename)),
    ("POST", "/files/{name}/release", R(View)),
    ("POST", "/files/{name}/new-revision", R(View)),
    ("POST", "/files/{name}/minor-edit", R(View)),
    ("POST", "/files/{name}/finish-minor-edit", R(View)),
    ("POST", "/files/{name}/retire", R(View)),
    ("POST", "/files/{name}/reinstate", R(View)),
    ("POST", "/files/{name}/transition", R(View)),
    ("POST", "/transition", R(View)),
    ("POST", "/transition-with-content", R(View)),
    ("POST", "/me/initials", Writer),
    ("GET", "/files/{name}/transitions", R(View)),
    ("GET", "/workflow", R(View)),
    ("PUT", "/admin/workflow", R(Admin)),
    ("GET", "/admin/log", R(Admin)),
    ("GET", "/folders", R(View)),
    ("POST", "/folders", R(Folders)),
    ("POST", "/folders/delete", R(Folders)),
    ("GET", "/variables", R(View)),
    ("POST", "/admin/variables", R(Admin)),
    ("PUT", "/admin/variables/{id}", R(Admin)),
    ("POST", "/admin/variables/order", R(Admin)),
    ("GET", "/admin/users", R(Admin)),
    ("POST", "/admin/users", R(Admin)),
    ("PUT", "/admin/users/{id}", R(Admin)),
    ("POST", "/admin/users/{id}/password", R(Admin)),
    ("GET", "/admin/users/{id}/computers", R(Admin)),
    ("POST", "/admin/users/{id}/sign-out", R(Admin)),
    ("GET", "/admin/groups", R(Admin)),
    ("POST", "/admin/groups", R(Admin)),
    ("PUT", "/admin/groups/{id}", R(Admin)),
    ("DELETE", "/admin/groups/{id}", R(Admin)),
];

struct Server {
    dir: TempDir,
    address: SocketAddr,
    // Stops the server when the test ends.
    _runtime: tokio::runtime::Runtime,
}

/// Made as the test runs, so that no password is ever written down.
fn a_password() -> String {
    uuid::Uuid::new_v4().to_string()
}

fn admin() -> Actor {
    Actor {
        user: "k".into(),
        computer: "PC".into(),
    }
}

fn start() -> Server {
    let dir = TempDir::new().unwrap();
    let root = dir.path().join("vault");
    Vault::create(&root).unwrap();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let listener = runtime
        .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
        .unwrap();
    let address = listener.local_addr().unwrap();
    runtime.spawn(async move { axum::serve(listener, pdm_server::app(root)).await });
    Server {
        dir,
        address,
        _runtime: runtime,
    }
}

impl Server {
    fn root(&self) -> PathBuf {
        self.dir.path().join("vault")
    }

    fn vault(&self) -> Vault {
        Vault::open(&self.root()).unwrap()
    }

    fn send(&self, key: &str, method: &str, path: &str, body: &[u8]) -> (u16, Value) {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .allow_non_standard_methods(true)
            .build()
            .into();
        let request = ureq::http::Request::builder()
            .method(method)
            .uri(format!("http://{}/api/v1{path}", self.address))
            .header("Authorization", format!("Bearer {key}"));
        let mut response = if method == "GET" {
            agent.run(request.body(()).unwrap())
        } else {
            agent.run(request.body(body.to_vec()).unwrap())
        }
        .unwrap();
        let status = response.status().as_u16();
        let body = response.body_mut().read_to_vec().unwrap();
        (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
    }

    /// A key for a new user whose one group has these rights.
    fn user(&self, name: &str, rights: &[Right], can_write: bool) -> String {
        let vault = self.vault();
        let group = GroupInput {
            name: format!("group of {name}"),
            rights: rights.to_vec(),
            members: None,
            changed: None,
        };
        let group = vault.add_group(&admin(), &group).unwrap();
        let password = a_password();
        let user = NewUser {
            username: name.into(),
            full_name: String::new(),
            password: password.clone(),
            groups: vec![group.id],
            initials: String::new(),
        };
        vault.add_user(&admin(), &user).unwrap();
        vault.sign_in(name, &password, name, can_write).unwrap().key
    }
}

/// A real path for a route.
fn path(pattern: &str) -> String {
    pattern
        .replace("{name}", "A")
        .replace("{number}", "1")
        .replace("{id}", "999")
}

#[test]
fn every_request_says_what_it_needs() {
    assert_eq!(pdm_server::routes(), ROUTES);
    // Nothing gets into the server beside the table that the list above comes from: apart from the
    // loop over it, there are only signing in, the web page, /health and /health/jobs.
    let source = include_str!("../src/lib.rs");
    assert_eq!(source.matches(".route(").count(), 7);
    assert_eq!(source.matches(".nest(").count(), 1);
    for other in [".merge(", ".fallback", ".route_service(", ".nest_service("] {
        assert_eq!(source.matches(other).count(), 0, "{other}");
    }
}

#[test]
fn a_request_is_refused_without_the_right() {
    let s = start();
    s.vault().set_password("k", &a_password()).unwrap();
    let nothing = s.user("nothing", &[], true);
    let reader = s.user("reader", &Right::ALL, false);
    for &(method, route, needs) in ROUTES {
        // Signing out would end the key.
        if route == "/sign-out" {
            continue;
        }
        let path = path(route);
        for key in ["", "pdm_wrong"] {
            assert_eq!(s.send(key, method, &path, b"{}").0, 401, "{method} {path}");
        }
        let status = s.send(&nothing, method, &path, b"{}").0;
        match needs {
            R(right) => {
                assert_eq!(status, 403, "{method} {path} without {right}");
                // Every other right is not enough, and that one alone is.
                let others: Vec<Right> = Right::ALL.into_iter().filter(|&r| r != right).collect();
                let name = uuid::Uuid::new_v4().to_string();
                let without = s.user(&name, &others, true);
                assert_eq!(
                    s.send(&without, method, &path, b"{}").0,
                    403,
                    "{method} {path}"
                );
                let name = uuid::Uuid::new_v4().to_string();
                let with = s.user(&name, &[right], true);
                let status = s.send(&with, method, &path, b"{}").0;
                assert!(![401, 403].contains(&status), "{method} {path}: {status}");
            }
            Key | Writer => assert!(![401, 403].contains(&status), "{method} {path}: {status}"),
        }
        // A key that only reads changes nothing, whatever its user may do.
        if method != "GET" {
            assert_eq!(
                s.send(&reader, method, &path, b"{}").0,
                403,
                "{method} {path}"
            );
        }
    }
    assert_eq!(s.send(&nothing, "POST", "/sign-out", b"").0, 200);
    assert_eq!(s.send(&nothing, "GET", "/me", b"").0, 401);
}

#[test]
fn me_says_who_and_what() {
    let s = start();
    let key = s.user("u", &[View, Edit], true);
    let (status, me) = s.send(&key, "GET", "/me", b"");
    assert_eq!(status, 200);
    let expected = json!({"user": "u", "computer": "u", "admin": false, "full_name": "",
        "initials": "",
        "rights": ["view", "edit"], "api": 2});
    assert_eq!(me, expected);
    // A user sets their own initials.
    let body = br#"{"initials":"kj"}"#;
    assert_eq!(s.send(&key, "POST", "/me/initials", body).0, 200);
    assert_eq!(s.send(&key, "GET", "/me", b"").1["initials"], "KJ");
    let long = br#"{"initials":"abcdef"}"#;
    assert_eq!(s.send(&key, "POST", "/me/initials", long).0, 400);
}

#[test]
fn an_administrator_manages_users_and_their_computers() {
    let s = start();
    let password = a_password();
    s.vault().set_password("k", &password).unwrap();
    let k = s.vault().sign_in("k", &password, "PC", true).unwrap().key;
    let body =
        json!({"username": "bob", "full_name": "Bob B", "password": a_password(), "groups": [2]});
    let (status, bob) = s.send(&k, "POST", "/admin/users", body.to_string().as_bytes());
    assert_eq!(status, 200, "{bob}");
    let id = bob["id"].as_i64().unwrap();
    let password = a_password();
    let body = json!({"password": password}).to_string();
    let path = format!("/admin/users/{id}/password");
    assert_eq!(s.send(&k, "POST", &path, body.as_bytes()).0, 200);
    let theirs = s
        .vault()
        .sign_in("bob", &password, "B-PC", true)
        .unwrap()
        .key;
    assert_eq!(s.send(&theirs, "GET", "/me", b"").0, 200);
    let (_, computers) = s.send(&k, "GET", &format!("/admin/users/{id}/computers"), b"");
    assert_eq!(computers[0]["computer"], "B-PC");
    assert!(computers[0]["last_used"].is_string(), "{computers}");
    let path = format!("/admin/users/{id}/sign-out");
    assert_eq!(s.send(&k, "POST", &path, br#"{"computer":"B-PC"}"#).0, 200);
    assert_eq!(s.send(&theirs, "GET", "/me", b"").0, 401);

    // Disabling ends the sign-ins at once. The whole object goes back, as it was read.
    let theirs = s
        .vault()
        .sign_in("bob", &password, "B-PC", true)
        .unwrap()
        .key;
    let (_, users) = s.send(&k, "GET", "/admin/users", b"");
    let mut bob = users
        .as_array()
        .unwrap()
        .iter()
        .find(|u| u["id"] == id)
        .unwrap()
        .clone();
    bob["enabled"] = json!(false);
    let path = format!("/admin/users/{id}");
    let (status, changed) = s.send(&k, "PUT", &path, bob.to_string().as_bytes());
    assert_eq!(status, 200, "{changed}");
    assert_eq!(s.send(&theirs, "GET", "/me", b"").0, 401);
    // The same again is a stale edit.
    let (status, reply) = s.send(&k, "PUT", &path, bob.to_string().as_bytes());
    assert_eq!(status, 409, "{reply}");

    // A bad request is never quoted back.
    let (status, reply) = s.send(
        &k,
        "POST",
        "/admin/users",
        json!(password).to_string().as_bytes(),
    );
    assert_eq!(
        (status, &reply["error"]),
        (400, &json!("the request is not right"))
    );
}

#[test]
fn a_user_changes_their_own_password() {
    let s = start();
    let old = a_password();
    s.vault().set_password("k", &old).unwrap();
    let here = s.vault().sign_in("k", &old, "PC", true).unwrap().key;
    assert_eq!(s.send(&here, "GET", "/me", b"").0, 200);
    let there = s.vault().sign_in("k", &old, "LAPTOP", true).unwrap().key;
    let new = a_password();
    let change = |old: &str| json!({"old": old, "new": new}).to_string();
    let (status, reply) = s.send(
        &here,
        "POST",
        "/me/password",
        change("not it at all").as_bytes(),
    );
    assert_eq!(status, 403, "{reply}");
    assert_eq!(reply["error"], "the old password is not right");
    assert_eq!(
        s.send(&here, "POST", "/me/password", change(&old).as_bytes())
            .0,
        200
    );
    assert_eq!(s.send(&here, "GET", "/me", b"").0, 200);
    assert_eq!(s.send(&there, "GET", "/me", b"").0, 401);
    assert!(s.vault().sign_in("k", &old, "PC", true).is_err());
    s.vault().sign_in("k", &new, "PC", true).unwrap();
}

#[test]
fn only_an_administrator_undoes_someone_elses_check_out() {
    let s = start();
    s.vault().set_password("k", &a_password()).unwrap();
    let mine = s.user("u", &[View, Edit], true);
    let theirs = s.user("v", &[View, Edit], true);
    let boss = s.user("w", &[View, Edit, Admin], true);
    s.vault()
        .add(&admin(), "P.txt", &b"one"[..], &Default::default())
        .unwrap();
    assert_eq!(s.send(&mine, "POST", "/files/P.txt/check-out", b"").0, 200);
    let force = "/files/P.txt/undo-check-out?force=true";
    let (status, reply) = s.send(&theirs, "POST", force, b"");
    assert_eq!(status, 403, "{reply}");
    assert_eq!(s.send(&boss, "POST", force, b"").0, 200);
}

#[test]
fn a_change_of_state_can_carry_a_comment() {
    let s = start();
    let key = s.user("u", &[View, Edit], true);
    s.vault()
        .add(&admin(), "P.txt", &b"one"[..], &Default::default())
        .unwrap();
    let vault = s.vault();
    for (key, step) in [("check", "Checked"), ("approve", "Approved")] {
        let values = [
            (format!("{step} By"), "ab".to_owned()),
            (format!("{step} Date"), "2026-01-02".to_owned()),
        ];
        let said = vault::Said {
            comment: None,
            values: values.into(),
        };
        vault
            .transition(&admin(), "P.txt", vault::Which::Key(key), &said)
            .unwrap();
    }
    let (status, file) = s.send(
        &key,
        "POST",
        "/files/P.txt/release",
        br#"{"comment":"first"}"#,
    );
    assert_eq!(status, 200, "{file}");
    assert_eq!(
        (
            &file["state"],
            &file["state_name"],
            &file["state_kind"],
            &file["next_revision"]
        ),
        (
            &json!("released"),
            &json!("Released"),
            &json!("released"),
            &json!(1)
        )
    );
    let (_, usable) = s.send(&key, "GET", "/files/P.txt/transitions", b"");
    let id = usable
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["key"] == "retire")
        .unwrap()["id"]
        .clone();
    let body = json!({"transition": id, "comment": "old"}).to_string();
    let (status, file) = s.send(&key, "POST", "/files/P.txt/transition", body.as_bytes());
    assert_eq!(
        (status, &file["state"]),
        (200, &json!("obsolete")),
        "{file}"
    );
    let (_, log) = s.send(&key, "GET", "/log", b"");
    assert_eq!(log[3]["comment"], "first");
    assert_eq!(
        (&log[4]["from"], &log[4]["to"]),
        (&json!("Released"), &json!("Obsolete"))
    );
    let (_, versions) = s.send(&key, "GET", "/files/P.txt/versions", b"");
    assert_eq!(versions[0]["state_changes"][3]["comment"], "old");

    // The workflow goes back as it was read, and nothing a newer program adds is swallowed.
    let boss = s.user("boss", &[View, Admin], true);
    let (_, mut workflow) = s.send(&boss, "GET", "/workflow", b"");
    let body = workflow.to_string();
    assert_eq!(
        s.send(&boss, "PUT", "/admin/workflow", body.as_bytes()).0,
        200
    );
    workflow["changed"] = json!(2);
    workflow["transitions"][0]["timers"] = json!([]);
    let body = workflow.to_string();
    let (status, reply) = s.send(&boss, "PUT", "/admin/workflow", body.as_bytes());
    assert_eq!(status, 400, "{reply}");
    assert!(reply["error"].as_str().unwrap().contains("timers"));
}

#[test]
fn configurations_travel_in_the_first_line_of_an_upload() {
    let s = start();
    let key = s.user("u", &[View, Edit, Rename], true);
    let upload = |header: Value, content: &str| {
        let mut body = header.to_string().into_bytes();
        body.push(b'\n');
        body.extend_from_slice(content.as_bytes());
        body
    };
    let checksum = |content: &str| {
        vault::Checksum::of(content.as_bytes())
            .unwrap()
            .0
            .to_string()
    };
    let header = json!({
        "checksum": checksum("p"),
        "configurations": {"Short": {"Material": "S355"}}, "active_configuration": "Short",
    });
    let (status, reply) = s.send(&key, "POST", "/files/P.SLDPRT/add", &upload(header, "p"));
    assert_eq!(status, 200, "{reply}");
    let header = json!({
        "checksum": checksum("a"),
        "references": [{"name": "P.SLDPRT", "quantity": 2, "configuration": "Short"}],
    });
    let (status, reply) = s.send(&key, "POST", "/files/A.SLDASM/add", &upload(header, "a"));
    assert_eq!(status, 200, "{reply}");
    let (_, card) = s.send(&key, "GET", "/files/P.SLDPRT/versions/1/card", b"");
    assert_eq!(card["configurations"]["Short"]["Material"], "S355");
    assert_eq!(card["active_configuration"], "Short");
    let (_, used) = s.send(&key, "GET", "/files/A.SLDASM/versions/1/references", b"");
    assert_eq!(used[0]["configuration"], "Short");
    let header = json!({
        "moves": [{"name": "P.SLDPRT", "new_name": "Q.SLDPRT", "folder": ""}],
        "updates": [{
            "name": "A.SLDASM", "version": 1, "checksum": checksum("b"), "size": 1,
            "configurations": {"Default": {}},
        }],
    });
    let (status, reply) = s.send(&key, "POST", "/relocate", &upload(header, "b"));
    assert_eq!(status, 200, "{reply}");
    let (_, card) = s.send(&key, "GET", "/files/A.SLDASM/versions/2/card", b"");
    assert_eq!(card["configurations"], json!({"Default": {}}));
}

#[test]
fn the_admin_log_is_read_a_page_at_a_time() {
    let s = start();
    let boss = s.user("boss", &[View, Admin], true);
    s.user("other", &[View], true);
    let (status, all) = s.send(&boss, "GET", "/admin/log", b"");
    assert_eq!(status, 200, "{all}");
    let ids: Vec<i64> = all
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["id"].as_i64().unwrap())
        .collect();
    assert!(ids.len() > 2 && ids.is_sorted_by(|a, b| a > b), "{ids:?}");
    let path = format!("/admin/log?before={}&limit=1", ids[0]);
    let (_, page) = s.send(&boss, "GET", &path, b"");
    assert_eq!(page.as_array().unwrap().len(), 1);
    assert_eq!(page[0]["id"], ids[1]);
}

#[test]
fn a_request_keeps_the_users_id_in_the_history() {
    let s = start();
    let key = s.user("u", &[View, Edit], true);
    let mut body = json!({"checksum": vault::Checksum::of(&b"p"[..]).unwrap().0.to_string()})
        .to_string()
        .into_bytes();
    body.extend_from_slice(b"\np");
    let (status, reply) = s.send(&key, "POST", "/files/P.txt/add", &body);
    assert_eq!(status, 200, "{reply}");
    let (status, _) = s.send(&key, "POST", "/files/P.txt/check-out", b"");
    assert_eq!(status, 200);
    let boss = s.user("boss", &[View, Admin], true);
    let (_, users) = s.send(&boss, "GET", "/admin/users", b"");
    let user = users
        .as_array()
        .unwrap()
        .iter()
        .find(|u| u["username"] == "u")
        .unwrap();
    let mut change = user.clone();
    change["username"] = json!("Una");
    let path = format!("/admin/users/{}", user["id"]);
    let (status, reply) = s.send(&boss, "PUT", &path, change.to_string().as_bytes());
    assert_eq!(status, 200, "{reply}");
    // A check-out follows a new name, which it only can by the ID.
    let (_, file) = s.send(&boss, "GET", "/files/P.txt", b"");
    assert_eq!(file["checkout"]["user"], "Una");
}

//! Requests made for the administration window, and who is signed in. The window has no key of its
//! own: everything goes through here.

use std::fmt;

use anyhow::{Result, bail};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::client::Client;
use crate::settings::Settings;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub method: String,
    /// Without the /api/v1 in front. It may end in a query.
    pub path: String,
    #[serde(default)]
    pub body: Option<Value>,
}

/// A refusal, with what the window needs to act on it besides the words.
#[derive(Debug, Default)]
pub struct Refused {
    pub message: String,
    pub status: Option<u16>,
    pub signed_out: bool,
    /// The server is from before this was added to it.
    pub older: bool,
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Refused {}

const OLDER: &str = "the vault server is older than this program; upgrade it first";

/// Only the parts of the server that are for this. Signing in has commands of its own, so that
/// no password comes through here unlooked at, and files are never touched.
fn allowed(method: &str, path: &str) -> bool {
    let route = path.split('?').next().unwrap_or_default();
    let under = |start: &str| {
        route == start
            || route
                .strip_prefix(start)
                .is_some_and(|rest| rest.starts_with('/'))
    };
    // Nothing that a server or a proxy on the way might read as leading somewhere else.
    let plain = !path.contains("..")
        && !path.to_ascii_lowercase().contains("%2e")
        && !path.to_ascii_lowercase().contains("%2f")
        && path
            .chars()
            .all(|c| c.is_ascii_graphic() && c != '\\' && c != '#');
    // An action names a macro by its version and checksum.
    let versions = route.starts_with("/files/") && route.ends_with("/versions");
    let known = ["/admin", "/variables", "/workflow", "/me", "/folders"]
        .iter()
        .any(|start| under(start));
    plain
        && ["GET", "POST", "PUT", "DELETE"].contains(&method)
        && (known
            || (method == "GET" && (route == "/warnings" || route == "/jobs" || versions))
            || (method == "POST" && route.starts_with("/jobs/") && route.ends_with("/again")))
}

/// Whether the server says that it knows about users and groups.
pub fn knows_users(me: &Value) -> bool {
    me.get("api")
        .and_then(Value::as_u64)
        .is_some_and(|api| api >= 2)
}

pub fn api(client: &Client, request: &Request) -> Result<Value> {
    if !allowed(&request.method, &request.path) {
        bail!("that is not something this program may ask the server");
    }
    let (status, answer) = client.request(&request.method, &request.path, request.body.as_ref())?;
    if (200..300).contains(&status) {
        return Ok(answer);
    }
    let mut refused = Refused {
        message: match answer.get("error").and_then(Value::as_str) {
            Some(reason) => reason.to_owned(),
            None => format!("the server answered with status {status}"),
        },
        status: Some(status),
        signed_out: status == 401,
        older: false,
    };
    // An older server has no such path, and says so without any words of its own.
    if status == 404
        && client
            .request("GET", "/me", None)
            .is_ok_and(|(code, me)| code == 200 && !knows_users(&me))
    {
        refused.message = OLDER.to_owned();
        refused.older = true;
    }
    Err(refused.into())
}

/// Who is signed in here. Never fails for want of a server or a sign-in: that is part of the
/// answer.
pub fn session(settings: Option<&Settings>) -> Value {
    let mut session = json!({
        "signed_in": false, "user": "", "full_name": "", "initials": "", "admin": false, "rights": [],
        "server": "", "folder": "", "reachable": false, "api": 0, "keep": false,
        "clear_copies": true,
    });
    let Some(settings) = settings else {
        return session;
    };
    session["server"] = json!(settings.server);
    session["folder"] = json!(settings.folder);
    session["signed_in"] = json!(!settings.key.is_empty());
    session["keep"] = json!(settings.keep);
    session["clear_copies"] = json!(settings.clear_copies);
    if settings.key.is_empty() {
        return session;
    }
    match Client::new(&settings.server, &settings.key).request("GET", "/me", None) {
        Ok((200, me)) => {
            session["reachable"] = json!(true);
            session["api"] = json!(me.get("api").and_then(Value::as_u64).unwrap_or(1));
            session["user"] = me.get("user").cloned().unwrap_or_default();
            for field in ["full_name", "initials", "admin", "rights"] {
                if let Some(value) = me.get(field) {
                    session[field] = value.clone();
                }
            }
        }
        Ok((401, _)) => {
            session["reachable"] = json!(true);
            session["signed_in"] = json!(false);
        }
        // The key is kept, and may well be good when the server is back.
        _ => {}
    }
    session
}

#[cfg(test)]
mod tests {
    use super::allowed;

    #[test]
    fn only_the_administration_parts_of_the_server() {
        for path in [
            "/admin/users",
            "/admin/log?limit=5&before=9",
            "/variables",
            "/me/password",
        ] {
            assert!(allowed("GET", path), "{path}");
        }
        assert!(allowed("PUT", "/workflow"));
        assert!(allowed("GET", "/warnings"));
        assert!(!allowed("POST", "/warnings"));
        assert!(!allowed("PATCH", "/variables"));
        for path in [
            "/sign-in",
            "/files",
            "/metrics",
            "/admin/../files",
            "/admin/%2e%2e/files",
            "/me%2f..",
            "/admin\\users",
            "admin/users",
            "/admin users",
        ] {
            assert!(!allowed("GET", path), "{path}");
        }
    }
}

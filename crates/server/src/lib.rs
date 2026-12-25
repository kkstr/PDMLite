//! The vault over HTTP. This only translates requests into calls on the `vault` library, which
//! holds every rule. See `crates/README.md` for the list of requests.

use std::collections::BTreeMap;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path as FsPath, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::body::{Body, Bytes};
use axum::extract::{DefaultBodyLimit, FromRequestParts, Path, Query, Request, State};
use axum::handler::Handler;
use axum::http::request::Parts;
use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::MethodRouter;
use axum::{Extension, Json, Router};
use futures_util::{StreamExt, TryStreamExt, stream};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use tokio::runtime::Handle;
use tokio::sync::Mutex;
use tokio::sync::mpsc::{self, error::SendTimeoutError};
use tokio_stream::wrappers::ReceiverStream;
use tokio_util::io::{StreamReader, SyncIoBridge};
use vault::{
    Action, Actor, Card, CheckIn, Checksum, ConfigurationValues, Configurations, ContentRelease,
    Error, Export, FileInfo, Job, JobState, KeyInfo, Reference, Relocation, Right, Said,
    UpdateDetails, Vault, Version, Which,
};

mod admin;

type Root = Arc<FsPath>;

tokio::task_local! {
    /// The user whose key the request in hand came with.
    static ACTING: Option<i64>;
}

/// What a request needs, besides a working key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Needs {
    /// Any key, also one that only reads, which may then even post.
    Key,
    /// Any key that can change things.
    Writer,
    /// A key that has this right.
    Right(Right),
}

/// A request under `/api/v1` that needs a key. It can't be added without saying what it needs.
struct Route {
    method: &'static str,
    path: &'static str,
    needs: Needs,
    handler: MethodRouter<Root>,
}

macro_rules! route_of {
    ($name:ident, $method:literal) => {
        fn $name<H, T>(path: &'static str, needs: Needs, handler: H) -> Route
        where
            H: Handler<T, Root>,
            T: 'static,
        {
            Route {
                method: $method,
                path,
                needs,
                handler: axum::routing::$name(handler),
            }
        }
    };
}
route_of!(get, "GET");
route_of!(post, "POST");
route_of!(put, "PUT");
route_of!(delete, "DELETE");

/// Every request that needs a key, and what else it needs.
fn table(guessing: Arc<Mutex<Guessing>>) -> Vec<Route> {
    use Needs::{Key, Writer};
    let view = Needs::Right(Right::View);
    let edit = Needs::Right(Right::Edit);
    let rename = Needs::Right(Right::Rename);
    let remove = Needs::Right(Right::Delete);
    let admin = Needs::Right(Right::Admin);
    let folder = Needs::Right(Right::Folders);
    // Who may use a transition is up to the workflow, so the route only asks to see.
    let state = |path, action| Route {
        method: "POST",
        path,
        needs: view,
        handler: change_state(action),
    };
    vec![
        get("/me", Key, me),
        post("/me/password", Writer, move |key, root, headers, body| {
            own_password(guessing.clone(), key, root, headers, body)
        }),
        post("/sign-out", Key, sign_out),
        get("/warnings", view, warnings),
        get("/files", view, files),
        get("/files/{name}", view, file),
        get("/files/{name}/versions", view, versions),
        get("/files/{name}/versions/{number}/content", view, content),
        get("/files/{name}/exports", view, exports),
        get("/exports/{id}/content", view, export_content),
        get("/jobs", edit, jobs),
        post("/jobs/{id}/take", edit, take_job),
        post("/jobs/{id}/renew", edit, renew_job),
        post("/jobs/{id}/give-back", edit, give_back_job),
        post("/jobs/{id}/done", edit, finish_job),
        post("/jobs/{id}/skipped", edit, skip_job),
        post("/jobs/{id}/failed", edit, fail_job),
        post("/jobs/{id}/again", admin, redo_job),
        get(
            "/files/{name}/versions/{number}/references",
            view,
            references,
        ),
        get(
            "/files/{name}/versions/{number}/where-used",
            view,
            where_used,
        ),
        get("/files/{name}/versions/{number}/card", view, card),
        get("/files/{name}/revisions", view, revisions),
        get("/files/{name}/used-by", view, used_by),
        get("/log", view, log),
        post("/files/{name}/add", edit, add),
        post("/files/{name}/check-out", edit, check_out),
        post("/files/{name}/check-in", edit, check_in),
        get("/files/{name}/overwrite", view, overwritable),
        post("/files/{name}/overwrite", edit, overwrite),
        post("/files/{name}/add-dropped", edit, add_dropped),
        post("/files/{name}/undo-check-out", edit, undo_check_out),
        post("/files/{name}/delete", remove, delete_file),
        post("/files/{name}/recover", remove, recover),
        post("/files/{name}/move", rename, move_to),
        post("/relocate", rename, relocate),
        state("/files/{name}/release", Action::Release),
        state("/files/{name}/new-revision", Action::NewRevision),
        state("/files/{name}/minor-edit", Action::MinorEdit),
        state("/files/{name}/finish-minor-edit", Action::FinishMinorEdit),
        state("/files/{name}/retire", Action::Retire),
        state("/files/{name}/reinstate", Action::Reinstate),
        post("/files/{name}/transition", view, transition),
        post("/transition", view, transition_many),
        post("/transition-with-content", view, transition_with_content),
        post("/me/initials", Needs::Writer, own_initials),
        get("/files/{name}/transitions", view, admin::transitions),
        get("/workflow", view, admin::workflow),
        put("/admin/workflow", admin, admin::set_workflow),
        get("/admin/log", admin, admin::log),
        get("/folders", view, folders),
        post("/folders", folder, make_folder),
        post("/folders/delete", folder, remove_folder),
        get("/variables", view, admin::variables),
        post("/admin/variables", admin, admin::add_variable),
        put("/admin/variables/{id}", admin, admin::change_variable),
        post("/admin/variables/order", admin, admin::order_variables),
        get("/admin/users", admin, admin::users),
        post("/admin/users", admin, admin::add_user),
        put("/admin/users/{id}", admin, admin::change_user),
        post("/admin/users/{id}/password", admin, admin::set_password),
        get("/admin/users/{id}/computers", admin, admin::computers),
        post("/admin/users/{id}/sign-out", admin, admin::sign_out),
        get("/admin/groups", admin, admin::groups),
        post("/admin/groups", admin, admin::add_group),
        put("/admin/groups/{id}", admin, admin::change_group),
        delete("/admin/groups/{id}", admin, admin::delete_group),
    ]
}

/// The method, path and requirement of every request that needs a key.
pub fn routes() -> Vec<(&'static str, &'static str, Needs)> {
    let table = table(Arc::default());
    table
        .into_iter()
        .map(|route| (route.method, route.path, route.needs))
        .collect()
}

/// How long nothing may move in the middle of a transfer before it is given up. The programs on the
/// PCs wait as long for the server.
const SILENCE: Duration = Duration::from_secs(60);

/// Sending gets this many times as long. The server only sees a download move when much of what the
/// system holds for the connection has gone out, which on a slow line takes minutes.
const SEND_SILENCE: u32 = 10;

pub fn app(vault: PathBuf) -> Router {
    app_with(vault, SILENCE)
}

/// The same with another limit on silence, for tests.
pub fn app_with(vault: PathBuf, silence: Duration) -> Router {
    let root = Root::from(vault);
    let guessing = Arc::new(Mutex::new(Guessing::default()));
    let mut api = Router::new();
    for route in table(guessing.clone()) {
        let check = middleware::from_fn_with_state((root.clone(), route.needs), allow);
        api = api.route(route.path, route.handler.route_layer(check));
    }
    let api = api.route_layer(middleware::from_fn_with_state(root.clone(), require_key));
    // The one request without a key, added after the layer that asks for one.
    let api = api.route(
        "/sign-in",
        axum::routing::post(move |State(root): State<Root>, body: Bytes| {
            sign_in(guessing, root, body)
        })
        .layer(DefaultBodyLimit::max(MAX_SIGN_IN)),
    );
    Router::new()
        .route(
            "/",
            axum::routing::get(|| page("text/html", include_str!("../web/index.html"))),
        )
        .route(
            "/app.js",
            axum::routing::get(|| page("text/javascript", include_str!("../web/app.js"))),
        )
        .route(
            "/style.css",
            axum::routing::get(|| page("text/css", include_str!("../web/style.css"))),
        )
        .route("/health", {
            // Needs no key, so what it writes must not depend on how often it is asked.
            let stored = Arc::new(Mutex::new(None));
            axum::routing::get(move |State(root): State<Root>| health(stored, root))
        })
        .route("/health/jobs", axum::routing::get(jobs_health))
        .nest("/api/v1", api)
        .layer(middleware::from_fn(move |request, next| {
            limit_silence(silence, request, next)
        }))
        .with_state(root)
}

/// The limit that a request came in with, for what is sent back.
#[derive(Clone, Copy)]
struct Silence(Duration);

/// Ends a request's body with an error once nothing has come for so long. However long the whole
/// takes doesn't matter.
async fn limit_silence(silence: Duration, mut request: Request, next: Next) -> Response {
    request.extensions_mut().insert(Silence(silence));
    let request = request.map(|body| {
        let pieces = stream::unfold(Some(body.into_data_stream()), move |body| async move {
            let mut body = body?;
            match tokio::time::timeout(silence, body.next()).await {
                Ok(Some(Ok(piece))) => Some((Ok(piece), Some(body))),
                // Nothing is asked of it again after an error.
                Ok(Some(Err(e))) => Some((Err(io::Error::other(e)), None)),
                Ok(None) => None,
                Err(_) => {
                    let seconds = silence.as_secs();
                    let message = format!("nothing has come for {seconds} seconds");
                    Some((Err(io::Error::new(io::ErrorKind::TimedOut, message)), None))
                }
            }
        });
        Body::from_stream(pieces)
    });
    next.run(request).await
}

/// A refusal or failure, sent as `{"error": "..."}`.
struct Failure(StatusCode, String);

type Reply<T> = Result<Json<T>, Failure>;

impl IntoResponse for Failure {
    fn into_response(self) -> Response {
        (self.0, Json(serde_json::json!({ "error": self.1 }))).into_response()
    }
}

impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        let status = match error {
            Error::NoSuchFile(_) | Error::NoSuchVersion { .. } | Error::NotFound(_) => {
                StatusCode::NOT_FOUND
            }
            Error::Forbidden(_) => StatusCode::FORBIDDEN,
            // Not 401, which would tell a client that its key is wrong.
            Error::SignInRefused => StatusCode::FORBIDDEN,
            Error::InvalidName { .. }
            | Error::SelfReference(_)
            | Error::DuplicateReference(_)
            | Error::ZeroQuantity(_)
            | Error::ReferencesNotStated(_)
            | Error::NoSuchField(_)
            | Error::VaultField(_)
            | Error::ListedTwice(_)
            | Error::BadComputer
            | Error::TypeChanged(_)
            | Error::BadUsername
            | Error::BadPassword
            | Error::Invalid(_)
            | Error::ChecksumMismatch { .. } => StatusCode::BAD_REQUEST,
            Error::NameTaken(_)
            | Error::Renamed { .. }
            | Error::NeedsUpdates { .. }
            | Error::Outdated(_)
            | Error::CheckedOut { .. }
            | Error::NotCheckedOut(_)
            | Error::Deleted(_)
            | Error::NotDeleted(_)
            | Error::NotEditable { .. }
            | Error::NotAllowed { .. }
            | Error::NotReady { .. }
            | Error::EverReleased(_)
            | Error::Unread(_)
            | Error::HandMadeKey(_)
            | Error::StillUsed { .. }
            | Error::MixedVersions { .. }
            | Error::Conflict(_)
            | Error::Changed
            | Error::LastAdministrator => StatusCode::CONFLICT,
            _ => {
                eprintln!("error: {error}");
                StatusCode::INTERNAL_SERVER_ERROR
            }
        };
        Self(status, error.to_string())
    }
}

/// Runs `work` where waiting for the disk or database doesn't hold up other requests.
async fn with_vault<T: Send + 'static>(
    root: Root,
    work: impl FnOnce(&Vault) -> Result<T, Failure> + Send + 'static,
) -> Result<T, Failure> {
    // Set for every request that came with a key, by `require_key`.
    let user = ACTING.try_with(|user| *user).unwrap_or_default();
    tokio::task::spawn_blocking(move || {
        let mut vault = Vault::open(&root).map_err(|e| {
            // Said without paths, because this comes before the key is looked at.
            eprintln!("the vault can't be opened: {e}");
            let message = "the vault can't be opened; see the server's log".into();
            Failure(StatusCode::SERVICE_UNAVAILABLE, message)
        })?;
        vault.act_for(user);
        work(&vault)
    })
    .await
    .unwrap_or_else(|e| {
        eprintln!("error: {e}");
        let message = "the server hit a bug; see its log".into();
        Err(Failure(StatusCode::INTERNAL_SERVER_ERROR, message))
    })
}

/// The key in a request's headers.
fn bearer(headers: &HeaderMap) -> Option<&str> {
    let value = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    value.strip_prefix("Bearer ")
}

fn unknown_key() -> Failure {
    Failure(StatusCode::UNAUTHORIZED, "a valid key is needed".into())
}

/// Turns away every request without a working key.
async fn require_key(
    State(root): State<Root>,
    mut request: Request,
    next: Next,
) -> Result<Response, Failure> {
    let key = bearer(request.headers())
        .ok_or_else(unknown_key)?
        .to_owned();
    let key = with_vault(root, move |vault| Ok(vault.authenticate(&key)?))
        .await?
        .ok_or_else(unknown_key)?;
    let user = key.user_id;
    request.extensions_mut().insert(key);
    Ok(ACTING.scope(user, next.run(request)).await)
}

/// Refuses what the key may not do. Decided here, once, from the table of requests.
async fn allow(
    State((root, needs)): State<(Root, Needs)>,
    request: Request,
    next: Next,
) -> Result<Response, Failure> {
    let key = request
        .extensions()
        .get::<KeyInfo>()
        .cloned()
        .ok_or_else(unknown_key)?;
    let reads = request.method() == Method::GET || request.method() == Method::HEAD;
    let refusal = if !key.can_write && !reads && needs != Needs::Key {
        Some("this key can only read".to_owned())
    } else if let Needs::Right(right) = needs {
        let rights = with_vault(root, move |vault| Ok(vault.rights(&key)?)).await?;
        (!rights.contains(&right))
            .then(|| format!("you don't have the right to do this; it needs \"{right}\""))
    } else {
        None
    };
    if let Some(refusal) = refusal {
        // Closing the connection on a sender who is still busy would lose them the reason.
        let mut body = request.into_body().into_data_stream();
        while body.next().await.is_some_and(|piece| piece.is_ok()) {}
        return Err(Failure(StatusCode::FORBIDDEN, refusal));
    }
    Ok(next.run(request).await)
}

/// Whoever the request's key belongs to, as found by `require_key`.
struct Caller(Actor);

/// The same, with all that is known about the key.
struct Key(KeyInfo);

impl FromRequestParts<Root> for Key {
    type Rejection = Failure;

    async fn from_request_parts(parts: &mut Parts, _: &Root) -> Result<Self, Failure> {
        let key = parts.extensions.get::<KeyInfo>().ok_or_else(unknown_key)?;
        Ok(Self(key.clone()))
    }
}

impl FromRequestParts<Root> for Caller {
    type Rejection = Failure;

    async fn from_request_parts(parts: &mut Parts, _: &Root) -> Result<Self, Failure> {
        let key = parts.extensions.get::<KeyInfo>().ok_or_else(unknown_key)?;
        Ok(Self(key.actor.clone()))
    }
}

/// Wrong attempts in a row before there is a wait, and the longest wait.
const FREE_GUESSES: u32 = 5;
const MAX_WAIT: Duration = Duration::from_secs(30);
/// A username, a password and a computer name, with room to spare.
const MAX_SIGN_IN: usize = 4096;

/// Slows down guessing, for the whole server. Kept in memory only.
#[derive(Default)]
struct Guessing {
    wrong: u32,
    wait_until: Option<Instant>,
}

impl Guessing {
    fn wrong(&mut self) {
        self.wrong = self.wrong.saturating_add(1);
        if let Some(over) = self.wrong.checked_sub(FREE_GUESSES) {
            let wait = Duration::from_secs(1 << over.min(10)).min(MAX_WAIT);
            self.wait_until = Some(Instant::now() + wait);
        }
    }
}

/// Runs a check of a password, one at a time and more slowly after wrong ones.
async fn guarded<T: Send + 'static>(
    guessing: Arc<Mutex<Guessing>>,
    root: Root,
    check: impl FnOnce(&Vault) -> vault::Result<T> + Send + 'static,
) -> Result<T, Failure> {
    let too_many = |message: String| Failure(StatusCode::TOO_MANY_REQUESTS, message);
    // One at a time, because checking a password takes a fair amount of memory.
    let mut guessing = guessing
        .try_lock_owned()
        .map_err(|_| too_many("another sign-in is being checked; try again in a moment".into()))?;
    let now = Instant::now();
    if let Some(wait) = guessing
        .wait_until
        .and_then(|t| t.checked_duration_since(now))
    {
        let seconds = wait.as_secs() + 1;
        return Err(too_many(format!(
            "too many wrong sign-ins; try again in {seconds} s"
        )));
    }
    // The guard goes along, so that hanging up neither lets the next one in early nor goes
    // uncounted.
    with_vault(root, move |vault| {
        let result = check(vault);
        match &result {
            Err(Error::SignInRefused) => guessing.wrong(),
            _ => *guessing = Guessing::default(),
        }
        Ok(result?)
    })
    .await
}

#[derive(Deserialize)]
struct NewPassword {
    old: String,
    new: String,
}

async fn own_password(
    guessing: Arc<Mutex<Guessing>>,
    Key(key): Key,
    State(root): State<Root>,
    headers: HeaderMap,
    body: Bytes,
) -> Reply<Done> {
    let request: NewPassword = from_json(&body)?;
    let used = bearer(&headers).ok_or_else(unknown_key)?.to_owned();
    let Some(user) = key.user_id else {
        return Err(Failure(
            StatusCode::CONFLICT,
            "this key belongs to no user, so it has no password".into(),
        ));
    };
    guarded(guessing, root, move |vault| {
        vault.change_own_password(user, &used, &request.old, &request.new)
    })
    .await
    .map_err(|Failure(status, message)| match status {
        StatusCode::FORBIDDEN => Failure(status, "the old password is not right".into()),
        _ => Failure(status, message),
    })?;
    Ok(Json(Done {}))
}

/// Said in fixed words, because what the parser says can quote a password.
fn from_json<T: DeserializeOwned>(body: &[u8]) -> Result<T, Failure> {
    serde_json::from_slice(body)
        .map_err(|_| Failure(StatusCode::BAD_REQUEST, "the request is not right".into()))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SignIn {
    username: String,
    password: String,
    computer: String,
    read_only: bool,
}

#[derive(Serialize)]
struct SignedIn {
    key: String,
    user: String,
    computer: String,
}

async fn sign_in(
    guessing: Arc<Mutex<Guessing>>,
    root: Root,
    body: Bytes,
) -> Result<Response, Failure> {
    // Said in fixed words, because what the parser says can quote the password.
    let request: SignIn = serde_json::from_slice(&body).map_err(|_| {
        Failure(
            StatusCode::BAD_REQUEST,
            "the sign-in request is not right".into(),
        )
    })?;
    let signed = guarded(guessing, root, move |vault| {
        vault.sign_in(
            &request.username,
            &request.password,
            &request.computer,
            !request.read_only,
        )
    })
    .await?;
    let reply = SignedIn {
        key: signed.key,
        user: signed.actor.user,
        computer: signed.actor.computer,
    };
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(reply)).into_response())
}

/// Revokes the request's own key, if signing in made it.
async fn sign_out(_: Caller, State(root): State<Root>, headers: HeaderMap) -> Reply<SignOut> {
    let key = bearer(&headers).ok_or_else(unknown_key)?.to_owned();
    with_vault(root, move |vault| {
        Ok(Json(SignOut {
            revoked: vault.sign_out(&key)?,
        }))
    })
    .await
}

#[derive(Serialize)]
struct SignOut {
    revoked: bool,
}

/// Part of the web page. It holds no vault data, so it needs no key.
async fn page(kind: &str, content: &'static str) -> impl IntoResponse {
    let headers = [
        (header::CONTENT_TYPE, format!("{kind}; charset=utf-8")),
        // Always ask again, so that a new server version is never shown with an old page.
        (header::CACHE_CONTROL, "no-cache".to_owned()),
        // The browser refuses scripts and requests from anywhere but this server, so that text in
        // the vault could not misuse the key even if the page had a mistake in it.
        (
            header::CONTENT_SECURITY_POLICY,
            "default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; \
             img-src 'self' data:; form-action 'none'; base-uri 'none'; frame-ancestors 'none'"
                .to_owned(),
        ),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_owned()),
    ];
    (headers, content)
}

/// How long one look at whether files can be stored is believed.
const PROBE_EVERY: Duration = Duration::from_secs(60);

async fn health(
    last: Arc<Mutex<Option<(Instant, bool)>>>,
    root: Root,
) -> Result<&'static str, Failure> {
    let mut last = last.lock_owned().await;
    with_vault(root, move |vault| {
        let stores = match *last {
            Some((at, stores)) if at.elapsed() < PROBE_EVERY => stores,
            _ => {
                let probe = vault.check_can_store();
                if let Err(e) = &probe {
                    eprintln!("the vault can't store anything: {e}");
                }
                let stores = probe.is_ok();
                *last = Some((Instant::now(), stores));
                stores
            }
        };
        if stores {
            Ok("ok")
        } else {
            // Said without paths, because anyone can ask.
            Err(Failure(
                StatusCode::SERVICE_UNAVAILABLE,
                "the vault can't store anything".into(),
            ))
        }
    })
    .await
}

/// Whether the timed damage check and backups are well, for a program that watches the server. Says no
/// more than that, because anyone can ask: what is wrong is among the warnings.
async fn jobs_health(State(root): State<Root>) -> Result<&'static str, Failure> {
    let warnings = vault::jobs::warnings(&root, jiff::Timestamp::now()).map_err(|e| {
        eprintln!("the records of the timed jobs can't be read: {e}");
    });
    match warnings {
        Ok(warnings) if warnings.is_empty() => Ok("ok"),
        _ => Err(Failure(
            StatusCode::SERVICE_UNAVAILABLE,
            "a backup or damage check needs attention".into(),
        )),
    }
}

/// Backups and damage checks that need attention. Empty when all is well.
async fn warnings(_: Caller, State(root): State<Root>) -> Reply<Vec<String>> {
    // Asked of the job records alone, without opening the vault.
    let warnings = vault::jobs::warnings(&root, jiff::Timestamp::now())?;
    Ok(Json(warnings))
}

/// Who the key belongs to, so that a client can tell which check-outs are its own, and what it
/// may do, so that a client can hide the rest.
#[derive(Deserialize)]
struct InitialsRequest {
    initials: String,
}

async fn own_initials(Key(key): Key, State(root): State<Root>, body: Bytes) -> Reply<Done> {
    let request: InitialsRequest = from_json(&body)?;
    with_vault(root, move |vault| {
        vault.set_own_initials(&key, &request.initials)?;
        Ok(Json(Done {}))
    })
    .await
}

async fn me(Key(key): Key, State(root): State<Root>) -> Reply<vault::Me> {
    with_vault(root, move |vault| Ok(Json(vault.me(&key)?))).await
}

#[derive(Deserialize)]
struct FilesQuery {
    #[serde(default)]
    deleted: bool,
    search: Option<String>,
}

async fn files(
    _: Caller,
    State(root): State<Root>,
    Query(query): Query<FilesQuery>,
) -> Reply<Vec<FileInfo>> {
    with_vault(root, move |vault| {
        Ok(Json(if query.deleted {
            vault.deleted_files()?
        } else if let Some(text) = query.search {
            vault.search(&text)?
        } else {
            vault.files()?
        }))
    })
    .await
}

async fn file(_: Caller, State(root): State<Root>, Path(name): Path<String>) -> Reply<FileInfo> {
    with_vault(root, move |vault| Ok(Json(vault.file(&name)?))).await
}

/// A version with the changes of state that were made on it.
#[derive(Serialize)]
struct VersionAnswer {
    #[serde(flatten)]
    version: Version,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    state_changes: Vec<vault::LogEntry>,
}

async fn versions(
    _: Caller,
    State(root): State<Root>,
    Path(name): Path<String>,
) -> Reply<Vec<VersionAnswer>> {
    with_vault(root, move |vault| {
        let changes = vault.state_changes(&name)?;
        let versions = vault.history(&name)?.into_iter().map(|version| {
            let state_changes = changes
                .iter()
                .filter(|change| change.version == Some(version.number))
                .cloned()
                .collect();
            VersionAnswer {
                version,
                state_changes,
            }
        });
        Ok(Json(versions.collect()))
    })
    .await
}

async fn references(
    _: Caller,
    State(root): State<Root>,
    Path((name, number)): Path<(String, u32)>,
) -> Reply<Vec<vault::ConfiguredUse>> {
    with_vault(root, move |vault| {
        Ok(Json(vault.configured_references(&name, Some(number))?))
    })
    .await
}

async fn where_used(
    _: Caller,
    State(root): State<Root>,
    Path((name, number)): Path<(String, u32)>,
) -> Reply<Vec<vault::UsedVersion>> {
    with_vault(root, move |vault| {
        Ok(Json(vault.where_used(&name, Some(number))?))
    })
    .await
}

#[derive(Deserialize)]
struct LogQuery {
    #[serde(default)]
    after: i64,
}

async fn log(
    _: Caller,
    State(root): State<Root>,
    Query(query): Query<LogQuery>,
) -> Reply<Vec<vault::LogEntry>> {
    with_vault(root, move |vault| Ok(Json(vault.log(query.after)?))).await
}

/// Passes what is written to it on to the response, always holding back the latest piece. Damage
/// only shows once everything has been read, so the end must not be sent before then.
struct ToResponse {
    sender: mpsc::Sender<io::Result<Bytes>>,
    silence: Duration,
    held: Bytes,
}

impl ToResponse {
    fn send(&self, piece: io::Result<Bytes>) -> io::Result<()> {
        Handle::current()
            .block_on(self.sender.send_timeout(piece, self.silence))
            .map_err(|e| match e {
                SendTimeoutError::Timeout(_) => io::ErrorKind::TimedOut.into(),
                SendTimeoutError::Closed(_) => io::ErrorKind::BrokenPipe.into(),
            })
    }
}

impl Write for ToResponse {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let ready = std::mem::replace(&mut self.held, Bytes::copy_from_slice(bytes));
        if !ready.is_empty() {
            self.send(Ok(ready))?;
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

async fn content(
    _: Caller,
    State(root): State<Root>,
    Extension(silence): Extension<Silence>,
    Path((name, number)): Path<(String, u32)>,
) -> Result<Response, Failure> {
    let version = with_vault(root.clone(), move |vault| {
        Ok(vault.version(&name, Some(number))?)
    })
    .await?;
    Ok(send_stored(root, version.checksum, version.size, silence))
}

async fn export_content(
    _: Caller,
    State(root): State<Root>,
    Extension(silence): Extension<Silence>,
    Path(id): Path<i64>,
) -> Result<Response, Failure> {
    let export = with_vault(root.clone(), move |vault| Ok(vault.export(id)?)).await?;
    Ok(send_stored(root, export.checksum, export.size, silence))
}

/// The content is checked while it is sent. If it turns out to be damaged, the connection is cut
/// short, so the receiver sees a failed download and not a bad file.
fn send_stored(root: Root, checksum: Checksum, size: u64, Silence(silence): Silence) -> Response {
    let headers = [
        (header::CONTENT_TYPE, "application/octet-stream".to_owned()),
        (header::CONTENT_LENGTH, size.to_string()),
        (header::ETAG, format!("\"{checksum}\"")),
    ];
    let (sender, receiver) = mpsc::channel(4);
    tokio::task::spawn_blocking(move || {
        let mut response = ToResponse {
            sender,
            silence: silence * SEND_SILENCE,
            held: Bytes::new(),
        };
        let last = match Vault::open(&root)
            .and_then(|vault| vault.read_stored(&checksum, &mut response))
        {
            Ok(()) => Ok(std::mem::take(&mut response.held)),
            // The receiver hung up, so there is nobody to tell.
            Err(_) if response.sender.is_closed() => return,
            Err(e) => {
                eprintln!("error: {e}");
                Err(io::Error::other(e.to_string()))
            }
        };
        let _ = response.send(last);
    });
    (headers, Body::from_stream(ReceiverStream::new(receiver))).into_response()
}

/// The first line of an upload. The file's bytes follow straight after the line break.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UploadHeader {
    /// Required, so that a transfer error can never become a version.
    checksum: Checksum,
    #[serde(default)]
    comment: String,
    references: Option<Vec<Reference>>,
    #[serde(default)]
    card: BTreeMap<String, String>,
    configurations: Option<ConfigurationValues>,
    active_configuration: Option<String>,
    /// The version to replace. Only for the request that replaces one, which needs it.
    version: Option<u32>,
}

impl UploadHeader {
    /// Refuses a request to replace a version that was sent to where one would be added.
    fn adds(self) -> vault::Result<CheckIn> {
        if self.version.is_some() {
            let message = "a version is only replaced by a request to overwrite";
            return Err(Error::Invalid(message.into()));
        }
        Ok(self.into())
    }
}

/// Far more than an assembly with ten thousand references needs.
const MAX_HEADER: u64 = 8 * 1024 * 1024;

fn read_header<T: DeserializeOwned>(body: &mut impl BufRead) -> Result<T, Failure> {
    let bad = |message: String| Failure(StatusCode::BAD_REQUEST, message);
    let mut line = Vec::new();
    body.by_ref()
        .take(MAX_HEADER)
        .read_until(b'\n', &mut line)
        .map_err(|e| bad(format!("the upload was interrupted: {e}")))?;
    if line.pop() != Some(b'\n') {
        return Err(bad("the upload must start with one line of JSON".into()));
    }
    serde_json::from_slice(&line)
        .map_err(|e| bad(format!("the first line of the upload is not right: {e}")))
}

impl From<UploadHeader> for CheckIn {
    fn from(header: UploadHeader) -> Self {
        Self {
            comment: header.comment,
            expected: Some(header.checksum),
            references: header.references,
            card: header.card,
            configurations: Configurations {
                configurations: header.configurations,
                active_configuration: header.active_configuration,
            },
        }
    }
}

async fn upload<H: DeserializeOwned, T: Send + 'static>(
    root: Root,
    body: Body,
    store: impl FnOnce(&Vault, &mut dyn Read, H) -> vault::Result<T> + Send + 'static,
) -> Reply<T> {
    let body = body.into_data_stream().map_err(io::Error::other);
    let body = StreamReader::new(Box::pin(body));
    let body = SyncIoBridge::new(body);
    with_vault(root, move |vault| {
        let mut body = BufReader::new(body);
        let result =
            read_header(&mut body).and_then(|details| Ok(Json(store(vault, &mut body, details)?)));
        if result.is_err() {
            // Closing the connection on a sender who is still busy would lose them the reason.
            let _ = io::copy(&mut body, &mut io::sink());
        }
        result
    })
    .await
}

async fn add(
    Caller(actor): Caller,
    State(root): State<Root>,
    Path(name): Path<String>,
    body: Body,
) -> Reply<Version> {
    upload(root, body, move |vault, content, details: UploadHeader| {
        vault.add(&actor, &name, content, &details.adds()?)
    })
    .await
}

/// The first line of a file put into the vault folder in File Explorer.
#[derive(Deserialize)]
struct DroppedHeader {
    checksum: Checksum,
    /// The vault folder it lies in. Empty is the top one.
    #[serde(default)]
    folder: String,
}

/// A route of its own, so that a program that asks for this can tell a server that would add the
/// file without marking it: that one has no such route.
async fn add_dropped(
    Caller(actor): Caller,
    State(root): State<Root>,
    Path(name): Path<String>,
    body: Body,
) -> Reply<Version> {
    upload(root, body, move |vault, content, details: DroppedHeader| {
        let expected = Some(&details.checksum);
        vault.add_dropped(&actor, &name, &details.folder, content, expected)
    })
    .await
}

async fn check_in(
    Caller(actor): Caller,
    State(root): State<Root>,
    Path(name): Path<String>,
    body: Body,
) -> Reply<Version> {
    upload(root, body, move |vault, content, details: UploadHeader| {
        vault.check_in(&actor, &name, content, &details.adds()?)
    })
    .await
}

/// Whether a check-in may replace the latest version, and if not, why.
#[derive(Serialize)]
struct Overwritable {
    version: u32,
    reason: Option<String>,
}

async fn overwritable(
    _: Caller,
    State(root): State<Root>,
    Path(name): Path<String>,
) -> Reply<Overwritable> {
    with_vault(root, move |vault| {
        let (version, reason) = vault.overwritable(&name)?;
        Ok(Json(Overwritable { version, reason }))
    })
    .await
}

/// A check-in that replaces the latest version. A route of its own, so that an older server, which
/// has no such route, can't add a version instead.
async fn overwrite(
    Caller(actor): Caller,
    State(root): State<Root>,
    Path(name): Path<String>,
    body: Body,
) -> Reply<Version> {
    upload(root, body, move |vault, content, details: UploadHeader| {
        let version = details
            .version
            .ok_or_else(|| Error::Invalid("say which version to replace".into()))?;
        vault.overwrite(&actor, &name, version, content, &details.into())
    })
    .await
}

/// Every file whose latest version uses this one, including deleted files.
async fn used_by(
    _: Caller,
    State(root): State<Root>,
    Path(name): Path<String>,
) -> Reply<Vec<FileInfo>> {
    with_vault(root, move |vault| Ok(Json(vault.users(&name)?))).await
}

/// The first line of the body is a `Relocation`. The content of its updates follows, in order.
async fn relocate(
    Caller(actor): Caller,
    State(root): State<Root>,
    body: Body,
) -> Reply<Vec<FileInfo>> {
    upload(
        root,
        body,
        move |vault, content, mut header: serde_json::Value| {
            let (change, details) = relocation(&mut header)?;
            vault.relocate_with(&actor, &change, &details, content)
        },
    )
    .await
}

/// The first line of the body is a `ContentRelease`. The new content of its updates follows.
async fn transition_with_content(
    Key(key): Key,
    State(root): State<Root>,
    body: Body,
) -> Reply<Vec<FileInfo>> {
    upload(root, body, move |vault, content, change: ContentRelease| {
        vault.release_with_content(&key, &change, content)
    })
    .await
}

#[derive(Deserialize)]
struct JobQuery {
    state: Option<JobState>,
}

async fn jobs(
    _: Caller,
    State(root): State<Root>,
    Query(query): Query<JobQuery>,
) -> Reply<Vec<Job>> {
    with_vault(root, move |vault| Ok(Json(vault.export_jobs(query.state)?))).await
}

async fn take_job(Key(key): Key, State(root): State<Root>, Path(id): Path<i64>) -> Reply<Job> {
    with_vault(root, move |vault| Ok(Json(vault.take_job(&key, id)?))).await
}

async fn renew_job(Key(key): Key, State(root): State<Root>, Path(id): Path<i64>) -> Reply<Job> {
    with_vault(root, move |vault| Ok(Json(vault.renew_job(&key, id)?))).await
}

async fn give_back_job(Key(key): Key, State(root): State<Root>, Path(id): Path<i64>) -> Reply<Job> {
    with_vault(root, move |vault| Ok(Json(vault.give_back_job(&key, id)?))).await
}

#[derive(Deserialize)]
struct ExportHeader {
    name: String,
    checksum: Checksum,
}

/// The first line of the body names the file. Its content follows.
async fn finish_job(
    Key(key): Key,
    State(root): State<Root>,
    Path(id): Path<i64>,
    body: Body,
) -> Reply<Export> {
    upload(root, body, move |vault, content, header: ExportHeader| {
        vault.finish_job(&key, id, &header.name, &header.checksum, content)
    })
    .await
}

#[derive(Deserialize)]
struct JobMessage {
    #[serde(default)]
    message: String,
}

async fn skip_job(
    Key(key): Key,
    State(root): State<Root>,
    Path(id): Path<i64>,
    body: Bytes,
) -> Reply<Job> {
    let said: JobMessage = from_json(&body)?;
    with_vault(root, move |vault| {
        Ok(Json(vault.skip_job(&key, id, &said.message)?))
    })
    .await
}

async fn fail_job(
    Key(key): Key,
    State(root): State<Root>,
    Path(id): Path<i64>,
    body: Bytes,
) -> Reply<Job> {
    let said: JobMessage = from_json(&body)?;
    with_vault(root, move |vault| {
        Ok(Json(vault.fail_job(&key, id, &said.message)?))
    })
    .await
}

async fn redo_job(_: Caller, State(root): State<Root>, Path(id): Path<i64>) -> Reply<Job> {
    with_vault(root, move |vault| Ok(Json(vault.redo_job(id)?))).await
}

async fn exports(
    _: Caller,
    State(root): State<Root>,
    Path(name): Path<String>,
) -> Reply<Vec<Export>> {
    with_vault(root, move |vault| Ok(Json(vault.exports(&name)?))).await
}

/// Takes what an update says besides `vault::Update` out of the first line, and reads the rest as
/// before.
fn relocation(header: &mut serde_json::Value) -> vault::Result<(Relocation, Vec<UpdateDetails>)> {
    let bad = |e: serde_json::Error| {
        Error::Invalid(format!("the first line of the upload is not right: {e}"))
    };
    let mut details = Vec::new();
    let updates = header
        .get_mut("updates")
        .and_then(serde_json::Value::as_array_mut);
    for update in updates.into_iter().flatten() {
        let mut stated = serde_json::Map::new();
        if let Some(update) = update.as_object_mut() {
            for field in ["configurations", "active_configuration", "made_from"] {
                stated.extend(update.remove(field).map(|value| (field.to_owned(), value)));
            }
        }
        details.push(serde_json::from_value(stated.into()).map_err(bad)?);
    }
    let change = Relocation::deserialize(&*header).map_err(bad)?;
    Ok((change, details))
}

async fn check_out(
    Caller(actor): Caller,
    State(root): State<Root>,
    Path(name): Path<String>,
) -> Reply<Version> {
    with_vault(root, move |vault| Ok(Json(vault.check_out(&actor, &name)?))).await
}

#[derive(Deserialize)]
struct UndoQuery {
    #[serde(default)]
    force: bool,
}

#[derive(Serialize)]
struct Done {}

async fn undo_check_out(
    Key(key): Key,
    State(root): State<Root>,
    Path(name): Path<String>,
    Query(query): Query<UndoQuery>,
) -> Reply<Done> {
    with_vault(root, move |vault| {
        vault.undo_check_out_for(&key, &name, query.force)?;
        Ok(Json(Done {}))
    })
    .await
}

async fn delete_file(
    Caller(actor): Caller,
    State(root): State<Root>,
    Path(name): Path<String>,
) -> Reply<Done> {
    with_vault(root, move |vault| {
        vault.delete(&actor, &name)?;
        Ok(Json(Done {}))
    })
    .await
}

async fn recover(
    Caller(actor): Caller,
    State(root): State<Root>,
    Path(name): Path<String>,
) -> Reply<Done> {
    with_vault(root, move |vault| {
        vault.recover(&actor, &name)?;
        Ok(Json(Done {}))
    })
    .await
}

async fn card(
    _: Caller,
    State(root): State<Root>,
    Path((name, number)): Path<(String, u32)>,
) -> Reply<Card> {
    with_vault(root, move |vault| {
        Ok(Json(vault.card(&name, Some(number))?))
    })
    .await
}

async fn revisions(
    _: Caller,
    State(root): State<Root>,
    Path(name): Path<String>,
) -> Reply<Vec<vault::Revision>> {
    with_vault(root, move |vault| Ok(Json(vault.revisions(&name)?))).await
}

#[derive(Default, Deserialize)]
struct SaidRequest {
    comment: Option<String>,
    #[serde(default)]
    values: BTreeMap<String, String>,
}

impl SaidRequest {
    fn said(self) -> Said {
        Said {
            comment: self.comment,
            values: self.values,
        }
    }
}

fn change_state(action: Action) -> MethodRouter<Root> {
    axum::routing::post(
        move |Key(key): Key, State(root): State<Root>, Path(name): Path<String>, body: Bytes| async move {
            // These took nothing before there were comments, so nothing is still fine.
            let request: SaidRequest = if body.is_empty() {
                SaidRequest::default()
            } else {
                from_json(&body)?
            };
            with_vault(root, move |vault| {
                let which = Which::Action(action);
                Ok(Json(vault.transition_for(
                    &key,
                    &name,
                    which,
                    &request.said(),
                )?))
            })
            .await
        },
    )
}

#[derive(Deserialize)]
struct TransitionRequest {
    transition: i64,
    #[serde(flatten)]
    said: SaidRequest,
}

#[derive(Deserialize)]
struct ManyRequest {
    transition: i64,
    files: Vec<String>,
    #[serde(flatten)]
    said: SaidRequest,
}

async fn transition_many(
    Key(key): Key,
    State(root): State<Root>,
    body: Bytes,
) -> Reply<Vec<FileInfo>> {
    let request: ManyRequest = from_json(&body)?;
    with_vault(root, move |vault| {
        let which = Which::Id(request.transition);
        let said = request.said.said();
        let files = vault.transition_many_for(&key, &request.files, which, &said)?;
        Ok(Json(files))
    })
    .await
}

async fn transition(
    Key(key): Key,
    State(root): State<Root>,
    Path(name): Path<String>,
    body: Bytes,
) -> Reply<FileInfo> {
    let request: TransitionRequest = from_json(&body)?;
    with_vault(root, move |vault| {
        let which = Which::Id(request.transition);
        let said = request.said.said();
        Ok(Json(vault.transition_for(&key, &name, which, &said)?))
    })
    .await
}

#[derive(Deserialize, Serialize)]
struct Folder {
    folder: String,
}

#[derive(Deserialize, Serialize)]
struct FolderPath {
    path: String,
}

async fn folders(State(root): State<Root>) -> Reply<Vec<String>> {
    with_vault(root, move |vault| Ok(Json(vault.folders()?))).await
}

async fn make_folder(State(root): State<Root>, body: Bytes) -> Reply<FolderPath> {
    let FolderPath { path } = from_json(&body)?;
    with_vault(root, move |vault| {
        let path = vault.make_folder(&path)?;
        Ok(Json(FolderPath { path }))
    })
    .await
}

async fn remove_folder(State(root): State<Root>, body: Bytes) -> Reply<Done> {
    let FolderPath { path } = from_json(&body)?;
    with_vault(root, move |vault| {
        vault.remove_folder(&path)?;
        Ok(Json(Done {}))
    })
    .await
}

async fn move_to(
    Caller(actor): Caller,
    State(root): State<Root>,
    Path(name): Path<String>,
    Json(to): Json<Folder>,
) -> Reply<Folder> {
    with_vault(root, move |vault| {
        let folder = vault.move_to(&actor, &name, &to.folder)?;
        Ok(Json(Folder { folder }))
    })
    .await
}

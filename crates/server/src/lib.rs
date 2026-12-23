//! The vault over HTTP. This only translates requests into calls on the `vault` library, which
//! holds every rule. See `crates/README.md` for the list of requests.

use std::collections::BTreeMap;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path as FsPath, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::body::{Body, Bytes};
use axum::extract::{DefaultBodyLimit, FromRequestParts, Path, Query, Request, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{MethodRouter, get, post};
use axum::{Json, Router};
use futures_util::TryStreamExt;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;
use tokio::sync::mpsc;
use tokio_stream::wrappers::ReceiverStream;
use tokio_util::io::{StreamReader, SyncIoBridge};
use vault::{
    Action, Actor, Card, CheckIn, Checksum, Error, FileInfo, KeyInfo, Reference, Relocation, Vault,
    Version,
};

type Root = Arc<FsPath>;

pub fn app(vault: PathBuf) -> Router {
    let root = Root::from(vault);
    // Every route up to the layers below needs a key, whatever its handler asks for.
    let api = Router::new()
        .route("/me", get(me))
        .route("/warnings", get(warnings))
        .route("/files", get(files))
        .route("/files/{name}", get(file))
        .route("/files/{name}/versions", get(versions))
        .route("/files/{name}/versions/{number}/content", get(content))
        .route(
            "/files/{name}/versions/{number}/references",
            get(references),
        )
        .route(
            "/files/{name}/versions/{number}/where-used",
            get(where_used),
        )
        .route("/files/{name}/add", post(add))
        .route("/files/{name}/check-out", post(check_out))
        .route("/files/{name}/check-in", post(check_in))
        .route("/files/{name}/undo-check-out", post(undo_check_out))
        .route("/files/{name}/delete", post(delete))
        .route("/files/{name}/recover", post(recover))
        .route("/files/{name}/versions/{number}/card", get(card))
        .route("/files/{name}/revisions", get(revisions))
        .route("/files/{name}/move", post(move_to))
        .route("/files/{name}/release", change_state(Action::Release))
        .route(
            "/files/{name}/new-revision",
            change_state(Action::NewRevision),
        )
        .route("/files/{name}/minor-edit", change_state(Action::MinorEdit))
        .route(
            "/files/{name}/finish-minor-edit",
            change_state(Action::FinishMinorEdit),
        )
        .route("/files/{name}/retire", change_state(Action::Retire))
        .route("/files/{name}/reinstate", change_state(Action::Reinstate))
        .route("/files/{name}/used-by", get(used_by))
        .route("/relocate", post(relocate))
        .route("/log", get(log))
        .route_layer(middleware::from_fn(refuse_read_only_changes))
        // Below that layer, so that a read-only key can give itself up.
        .route("/sign-out", post(sign_out))
        .route_layer(middleware::from_fn_with_state(root.clone(), require_key));
    // The one request without a key, added after the layer that asks for one.
    let guessing = Arc::new(Mutex::new(Guessing::default()));
    let api = api.route(
        "/sign-in",
        post(move |State(root): State<Root>, body: Bytes| sign_in(guessing, root, body))
            .layer(DefaultBodyLimit::max(MAX_SIGN_IN)),
    );
    Router::new()
        .route(
            "/",
            get(|| page("text/html", include_str!("../web/index.html"))),
        )
        .route(
            "/app.js",
            get(|| page("text/javascript", include_str!("../web/app.js"))),
        )
        .route(
            "/style.css",
            get(|| page("text/css", include_str!("../web/style.css"))),
        )
        .route("/health", {
            // Needs no key, so what it writes must not depend on how often it is asked.
            let stored = Arc::new(Mutex::new(None));
            get(move |State(root): State<Root>| health(stored, root))
        })
        .nest("/api/v1", api)
        .with_state(root)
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
            Error::NoSuchFile(_) | Error::NoSuchVersion { .. } => StatusCode::NOT_FOUND,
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
            | Error::HandMadeKey(_)
            | Error::StillUsed { .. }
            | Error::MixedVersions { .. } => StatusCode::CONFLICT,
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
    tokio::task::spawn_blocking(move || work(&Vault::open(&root)?))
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
    request.extensions_mut().insert(key);
    Ok(next.run(request).await)
}

/// Decided here, once, so that a new request type can't forget it.
async fn refuse_read_only_changes(request: Request, next: Next) -> Result<Response, Failure> {
    let can_write = request
        .extensions()
        .get::<KeyInfo>()
        .is_some_and(|k| k.can_write);
    if !can_write && request.method() != Method::GET && request.method() != Method::HEAD {
        return Err(Failure(
            StatusCode::FORBIDDEN,
            "this key can only read".into(),
        ));
    }
    Ok(next.run(request).await)
}

/// Whoever the request's key belongs to, as found by `require_key`.
struct Caller(Actor);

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
    let signed = with_vault(root, move |vault| {
        let result = vault.sign_in(
            &request.username,
            &request.password,
            &request.computer,
            !request.read_only,
        );
        match &result {
            Err(Error::SignInRefused) => guessing.wrong(),
            _ => *guessing = Guessing::default(),
        }
        Ok(result?)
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

/// Backups and damage checks that need attention. Empty when all is well.
async fn warnings(_: Caller, State(root): State<Root>) -> Reply<Vec<String>> {
    // Asked of the job records alone, without opening the vault.
    let warnings = vault::jobs::warnings(&root, jiff::Timestamp::now())?;
    Ok(Json(warnings))
}

/// Who the key belongs to, so that a client can tell which check-outs are its own.
async fn me(Caller(actor): Caller) -> Json<Actor> {
    Json(actor)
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

async fn versions(
    _: Caller,
    State(root): State<Root>,
    Path(name): Path<String>,
) -> Reply<Vec<Version>> {
    with_vault(root, move |vault| Ok(Json(vault.history(&name)?))).await
}

async fn references(
    _: Caller,
    State(root): State<Root>,
    Path((name, number)): Path<(String, u32)>,
) -> Reply<Vec<vault::UsedVersion>> {
    with_vault(root, move |vault| {
        Ok(Json(vault.references(&name, Some(number))?))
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
    held: Bytes,
}

impl ToResponse {
    fn send(&self, piece: io::Result<Bytes>) -> io::Result<()> {
        self.sender
            .blocking_send(piece)
            .map_err(|_| io::ErrorKind::BrokenPipe.into())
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

/// The content is checked while it is sent. If it turns out to be damaged, the connection is cut
/// short, so the receiver sees a failed download and not a bad file.
async fn content(
    _: Caller,
    State(root): State<Root>,
    Path((name, number)): Path<(String, u32)>,
) -> Result<Response, Failure> {
    let version = with_vault(root.clone(), move |vault| {
        Ok(vault.version(&name, Some(number))?)
    })
    .await?;
    let headers = [
        (header::CONTENT_TYPE, "application/octet-stream".to_owned()),
        (header::CONTENT_LENGTH, version.size.to_string()),
        (header::ETAG, format!("\"{}\"", version.checksum)),
    ];
    let (sender, receiver) = mpsc::channel(4);
    tokio::task::spawn_blocking(move || {
        let mut response = ToResponse {
            sender,
            held: Bytes::new(),
        };
        let last = match Vault::open(&root).and_then(|vault| vault.read(&version, &mut response)) {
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
    Ok((headers, Body::from_stream(ReceiverStream::new(receiver))).into_response())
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
        }
    }
}

async fn upload<H: DeserializeOwned, T: Send + 'static>(
    root: Root,
    body: Body,
    store: impl FnOnce(&Vault, &mut dyn Read, H) -> vault::Result<T> + Send + 'static,
) -> Reply<T> {
    let body = StreamReader::new(body.into_data_stream().map_err(io::Error::other));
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
        vault.add(&actor, &name, content, &details.into())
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
        vault.check_in(&actor, &name, content, &details.into())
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
    upload(root, body, move |vault, content, change: Relocation| {
        vault.relocate(&actor, &change, content)
    })
    .await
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
    Caller(actor): Caller,
    State(root): State<Root>,
    Path(name): Path<String>,
    Query(query): Query<UndoQuery>,
) -> Reply<Done> {
    with_vault(root, move |vault| {
        vault.undo_check_out(&actor, &name, query.force)?;
        Ok(Json(Done {}))
    })
    .await
}

async fn delete(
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

fn change_state(action: Action) -> MethodRouter<Root> {
    post(
        move |Caller(actor): Caller, State(root): State<Root>, Path(name): Path<String>| async move {
            with_vault(root, move |vault| {
                Ok(Json(vault.change_state(&actor, &name, action)?))
            })
            .await
        },
    )
}

#[derive(Deserialize, Serialize)]
struct Folder {
    folder: String,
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

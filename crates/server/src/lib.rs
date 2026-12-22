//! The vault over HTTP. This only translates requests into calls on the `vault` library, which
//! holds every rule. See `crates/README.md` for the list of requests.

use std::collections::BTreeMap;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path as FsPath, PathBuf};
use std::sync::Arc;

use axum::body::{Body, Bytes};
use axum::extract::{FromRequestParts, Path, Query, State};
use axum::http::request::Parts;
use axum::http::{Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{MethodRouter, get, post};
use axum::{Json, Router};
use futures_util::TryStreamExt;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;
use tokio_stream::wrappers::ReceiverStream;
use tokio_util::io::{StreamReader, SyncIoBridge};
use vault::{
    Action, Actor, Card, CheckIn, Checksum, Error, FileInfo, Reference, Relocation, Vault, Version,
};

type Root = Arc<FsPath>;

pub fn app(vault: PathBuf) -> Router {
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
        .route("/log", get(log));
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
        .route("/health", get(health))
        .nest("/api/v1", api)
        .with_state(Root::from(vault))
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
            Error::InvalidName { .. }
            | Error::SelfReference(_)
            | Error::DuplicateReference(_)
            | Error::ZeroQuantity(_)
            | Error::ReferencesNotStated(_)
            | Error::NoSuchField(_)
            | Error::VaultField(_)
            | Error::ListedTwice(_)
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

/// Whoever the request's key belongs to. Every handler under `/api` must ask for this.
struct Caller(Actor);

impl FromRequestParts<Root> for Caller {
    type Rejection = Failure;

    async fn from_request_parts(parts: &mut Parts, root: &Root) -> Result<Self, Failure> {
        let unknown = || Failure(StatusCode::UNAUTHORIZED, "a valid key is needed".into());
        let key = parts
            .headers
            .get(header::AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.strip_prefix("Bearer "))
            .ok_or_else(unknown)?
            .to_owned();
        let key = with_vault(root.clone(), move |vault| Ok(vault.authenticate(&key)?))
            .await?
            .ok_or_else(unknown)?;
        // Decided here, once, so that a new request type can't forget it.
        if !key.can_write && parts.method != Method::GET && parts.method != Method::HEAD {
            return Err(Failure(
                StatusCode::FORBIDDEN,
                "this key can only read".into(),
            ));
        }
        Ok(Self(key.actor))
    }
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

async fn health(State(root): State<Root>) -> Result<&'static str, Failure> {
    with_vault(root, |_| Ok("ok")).await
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

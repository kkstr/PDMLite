//! Talks to the vault server.

use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use ureq::http::Response;
use ureq::{Agent, Body, SendBody, Timeout};
use vault::{Actor, Card, Export, FileInfo, Job, UsedVersion, Version};
use working::Source;

const TOO_OLD_TO_SIGN_IN: &str = "the vault server is too old to sign in with a password; upgrade it, or use a key from pdm key-add";
const TOO_OLD_TO_ADD: &str =
    "the vault server is too old to add files from File Explorer; upgrade it first";
pub const TOO_OLD_TO_REPLACE: &str =
    "the vault server is too old to replace a version; upgrade it first";
const TOO_OLD: &str = "the vault server is too old to rename or move files; upgrade it first";
/// Said when a change was sent but no proper answer came back.
const UNSURE: &str = "the change may have been stored; refresh and look before trying again";

/// Whether a request that changes the vault failed without telling whether it was stored.
pub fn unsure(error: &anyhow::Error) -> bool {
    format!("{error:#}").contains(UNSURE)
}

/// Said when the server gave no answer at all.
const UNREACHABLE: &str = "can't be reached";

/// Whether a request failed because the server didn't answer.
pub fn unreachable(error: &anyhow::Error) -> bool {
    format!("{error:#}").contains(UNREACHABLE)
}

/// How long the network may be silent. There is no limit on how long a whole request takes, so
/// that a large file on a slow line still gets there.
#[derive(Debug, Clone, Copy)]
pub struct Patience {
    /// Between two pieces sent or received.
    pub silence: Duration,
}

impl Default for Patience {
    fn default() -> Self {
        Self {
            silence: Duration::from_secs(60),
        }
    }
}

impl Patience {
    /// The server syncs an upload to disk and reads it all again before it answers, so the wait
    /// grows with the size. This allows for 5 MB a second, which a slow USB drive manages.
    fn for_upload(self, bytes: u64) -> Duration {
        self.silence + Duration::from_secs(bytes / 5_000_000)
    }
}

/// What signing in gives this computer.
#[derive(Deserialize)]
pub struct SignedIn {
    pub key: String,
    pub user: String,
    pub computer: String,
}

pub struct Client {
    patience: Patience,
    agent: Agent,
    server: String,
    key: String,
}

/// The first line of an upload, as described in `crates/README.md`.
#[derive(Serialize)]
pub struct UploadHeader<'a> {
    pub checksum: String,
    pub comment: &'a str,
    /// {name, version, quantity, configuration?} for each.
    pub references: Vec<Value>,
    pub card: &'a std::collections::BTreeMap<String, String>,
    /// What each configuration holds. Only for a server that knows of them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub configurations: Option<&'a Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_configuration: Option<&'a str>,
    /// The version to replace, and only for that.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<u32>,
}

/// Whether a check-in may replace the latest version, and if not, why.
#[derive(Deserialize)]
pub struct Overwritable {
    pub version: u32,
    pub reason: Option<String>,
}

impl Client {
    pub fn new(server: &str, key: &str) -> Self {
        Self::with_patience(server, key, Patience::default())
    }

    pub fn with_patience(server: &str, key: &str, patience: Patience) -> Self {
        // SOLIDWORKS waits for the helper, so nothing here may wait for ever. These limits start
        // again with every piece that gets through; the ones for a whole body would not.
        let config = Agent::config_builder()
            .http_status_as_error(false)
            .timeout_resolve(Some(Duration::from_secs(10)))
            // Only for reaching the server, so it doesn't matter to large files. Long enough for Windows
            // to try twice more when the first packet is lost.
            .timeout_connect(Some(Duration::from_secs(4)))
            .timeout_per_read(Some(patience.silence))
            .timeout_per_write(Some(patience.silence))
            .build();
        Self {
            patience,
            agent: config.into(),
            server: server.trim_end_matches('/').to_owned(),
            key: key.to_owned(),
        }
    }

    fn url(&self, path: &str) -> String {
        format!("{}/api/v1{path}", self.server)
    }

    fn auth(&self) -> String {
        format!("Bearer {}", self.key)
    }

    /// Turns a refusal into an error with the server's own words. `None` means "not found".
    fn check(&self, reply: Result<Response<Body>, ureq::Error>) -> Result<Option<Body>> {
        let reply =
            reply.map_err(|e| anyhow!("the vault server at {} {UNREACHABLE}: {e}", self.server))?;
        let status = reply.status();
        let mut body = reply.into_body();
        if status.is_success() {
            return Ok(Some(body));
        }
        if status.as_u16() == 404 {
            return Ok(None);
        }
        if status.as_u16() == 401 {
            bail!("the server doesn't accept this computer's key");
        }
        let text = body.read_to_string().unwrap_or_default();
        let reason = serde_json::from_str::<serde_json::Value>(&text)
            .ok()
            .and_then(|reply| Some(reply.get("error")?.as_str()?.to_owned()));
        bail!(reason.unwrap_or_else(|| format!("the server answered with status {status}")))
    }

    /// Like `check`, for a request that changes the vault. Without an answer there is no telling
    /// whether the server got as far as storing it, unless the connection was never made.
    fn check_change(&self, reply: Result<Response<Body>, ureq::Error>) -> Result<Option<Body>> {
        match reply {
            Err(e) if !never_sent(&e) => Err(anyhow!(
                "the vault server at {} didn't answer: {e}. {UNSURE}",
                self.server
            )),
            other => self.check(other),
        }
    }

    fn get<T: DeserializeOwned + Trusted>(&self, path: &str) -> Result<Option<T>> {
        let reply = self
            .agent
            .get(self.url(path))
            .header("Authorization", self.auth())
            .call();
        self.check(reply)?.map(parse).transpose()
    }

    fn need<T: DeserializeOwned + Trusted>(&self, name: &str, path: &str) -> Result<T> {
        self.get(path)?
            .with_context(|| format!("{name} is not in the vault"))
    }

    /// `answer` is how long to wait for the server once everything is sent.
    fn post<T: DeserializeOwned + Trusted>(
        &self,
        name: &str,
        action: &str,
        body: SendBody,
        answer: Duration,
    ) -> Result<T> {
        let reply = self
            .agent
            .post(self.url(&format!("/files/{}/{action}", encode(name))))
            .config()
            .timeout_per_read(Some(answer))
            .build()
            .header("Authorization", self.auth())
            .header("Content-Type", "application/octet-stream")
            .send(body);
        // A good answer that is cut off also leaves the caller not knowing.
        parse(
            self.check_change(reply)?
                .with_context(|| format!("{name} is not in the vault"))?,
        )
        .context(UNSURE)
    }

    /// Gets a key with the owner's username and password. Needs no key of its own.
    pub fn sign_in(&self, username: &str, password: &str, computer: &str) -> Result<SignedIn> {
        let reply = self
            .agent
            .post(self.url("/sign-in"))
            .config()
            // The password is not to be sent on anywhere else.
            .max_redirects(0)
            .build()
            .send_json(serde_json::json!({
                "username": username,
                "password": password,
                "computer": computer,
                "read_only": false,
            }));
        parse(self.check(reply)?.context(TOO_OLD_TO_SIGN_IN)?)
    }

    /// Revokes the key in use, if signing in made it.
    pub fn sign_out(&self) -> Result<()> {
        let reply = self
            .agent
            .post(self.url("/sign-out"))
            .header("Authorization", self.auth())
            .send(SendBody::none());
        self.check(reply)?;
        Ok(())
    }

    /// One request for the administration window, answered with the status and whatever came
    /// back. An error means that the server never answered.
    pub fn request(&self, method: &str, path: &str, body: Option<&Value>) -> Result<(u16, Value)> {
        let url = self.url(path);
        let auth = self.auth();
        let empty = serde_json::json!({});
        let body = body.unwrap_or(&empty);
        let reply = match method {
            "GET" => self.agent.get(url).header("Authorization", auth).call(),
            "DELETE" => self.agent.delete(url).header("Authorization", auth).call(),
            "POST" => self
                .agent
                .post(url)
                .header("Authorization", auth)
                .send_json(body),
            "PUT" => self
                .agent
                .put(url)
                .header("Authorization", auth)
                .send_json(body),
            _ => bail!("there is no such kind of request"),
        };
        let reply = match reply {
            Err(e) if method != "GET" && !never_sent(&e) => bail!(
                "the vault server at {} didn't answer: {e}. {UNSURE}",
                self.server
            ),
            other => other
                .map_err(|e| anyhow!("the vault server at {} {UNREACHABLE}: {e}", self.server))?,
        };
        let status = reply.status().as_u16();
        let text = reply.into_body().read_to_string().unwrap_or_default();
        Ok((status, serde_json::from_str(&text).unwrap_or(Value::Null)))
    }

    pub fn me(&self) -> Result<Actor> {
        self.get("/me")?.context("this is not a PDMLite server")
    }

    pub fn file(&self, name: &str) -> Result<Option<FileInfo>> {
        self.get(&format!("/files/{}", encode(name)))
    }

    pub fn files(&self) -> Result<Vec<FileInfo>> {
        self.need("the list of files", "/files")
    }

    /// Like `files`, and also says which entries were left out.
    pub fn files_and_refused(&self) -> Result<(Vec<FileInfo>, Vec<String>)> {
        let Listed(files, refused) = self.need("the list of files", "/files")?;
        Ok((files, refused))
    }

    /// The vault's folders that can be kept here, and what was wrong with the others. `None` from a
    /// server from before folders.
    pub fn folders_and_refused(&self) -> Result<Option<(Vec<String>, Vec<String>)>> {
        let Some(Folders(all)) = self.get("/folders")? else {
            return Ok(None);
        };
        let (mut folders, mut refused) = (Vec::new(), Vec::new());
        for folder in all {
            match folder.split('/').try_for_each(vault::check_name) {
                Ok(()) => folders.push(folder),
                Err(e) => refused.push(format!(
                    "the server sent a folder that can't be kept on this computer, so it was left out: {e}"
                )),
            }
        }
        Ok(Some((folders, refused)))
    }

    pub fn search(&self, text: &str) -> Result<Vec<FileInfo>> {
        self.need("search", &format!("/files?search={}", encode(text)))
    }

    pub fn card(&self, name: &str, version: u32) -> Result<Card> {
        self.need(
            name,
            &format!("/files/{}/versions/{version}/card", encode(name)),
        )
    }

    pub fn references(&self, name: &str, version: u32) -> Result<Vec<UsedVersion>> {
        let path = format!("/files/{}/versions/{version}/references", encode(name));
        self.need(name, &path)
    }

    pub fn where_used(&self, name: &str, version: u32) -> Result<Vec<UsedVersion>> {
        let path = format!("/files/{}/versions/{version}/where-used", encode(name));
        self.need(name, &path)
    }

    /// Every file whose latest version uses this one, including deleted files.
    pub fn used_by(&self, name: &str) -> Result<Vec<FileInfo>> {
        self.get(&format!("/files/{}/used-by", encode(name)))?
            .context(TOO_OLD)
    }

    /// Renames and moves files. `change` is as the server takes it, and `contents` are the new files
    /// for its updates, in the same order.
    pub fn relocate(&self, change: &Value, contents: &[PathBuf]) -> Result<Vec<FileInfo>> {
        let mut line = serde_json::to_vec(change)?;
        line.push(b'\n');
        let mut size = 0;
        let mut body: Box<dyn Read> = Box::new(io::Cursor::new(line));
        for path in contents {
            let file = File::open(path).with_context(|| format!("opening {}", path.display()))?;
            size += file.metadata()?.len();
            body = Box::new(body.chain(file));
        }
        let reply = self
            .agent
            .post(self.url("/relocate"))
            .config()
            .timeout_per_read(Some(self.patience.for_upload(size)))
            .build()
            .header("Authorization", self.auth())
            .header("Content-Type", "application/octet-stream")
            .send(SendBody::from_reader(&mut body));
        let Listed(files, refused) =
            parse(self.check_change(reply)?.context(TOO_OLD)?).context(UNSURE)?;
        // The files are told apart by their places in the list, so none may be missing.
        if let Some(why) = refused.first() {
            bail!("the vault has changed, but {why}");
        }
        Ok(files)
    }

    /// Moves files and stores new content for some of them, all in one step or not at all. The
    /// contents follow `change` in the order of its "updates".
    pub fn transition_with_content(
        &self,
        change: &Value,
        contents: &[PathBuf],
    ) -> Result<Vec<FileInfo>> {
        let mut line = serde_json::to_vec(change)?;
        line.push(b'\n');
        let mut size = 0;
        let mut body: Box<dyn Read> = Box::new(io::Cursor::new(line));
        for path in contents {
            let file = File::open(path).with_context(|| format!("opening {}", path.display()))?;
            size += file.metadata()?.len();
            body = Box::new(body.chain(file));
        }
        let reply = self
            .agent
            .post(self.url("/transition-with-content"))
            .config()
            .timeout_per_read(Some(self.patience.for_upload(size)))
            .build()
            .header("Authorization", self.auth())
            .header("Content-Type", "application/octet-stream")
            .send(SendBody::from_reader(&mut body));
        let reply = self
            .check_change(reply)?
            .context("the server can't store what is written at release")?;
        parse(reply).context(UNSURE)
    }

    /// Runs an action that needs nothing but the file's name.
    pub fn act<T: DeserializeOwned + Trusted>(&self, name: &str, action: &str) -> Result<T> {
        self.post(name, action, SendBody::none(), self.patience.silence)
    }

    /// The ways a file can go from the state it is in, for whoever asks. `None` from a server
    /// whose states are fixed.
    pub fn transitions(&self, name: &str) -> Result<Option<Value>> {
        let steps: Option<Steps> = self.get(&format!("/files/{}/transitions", encode(name)))?;
        Ok(steps.map(|steps| Value::Array(steps.0)))
    }

    /// Moves several files the same way, all of them or none. `body` is as the server takes it.
    pub fn transition(&self, body: &Value) -> Result<Vec<FileInfo>> {
        let reply = self
            .agent
            .post(self.url("/transition"))
            .header("Authorization", self.auth())
            .send_json(body);
        let reply = self
            .check_change(reply)?
            .context("the server is too old for this")?;
        parse(reply)
    }

    pub fn move_to(&self, name: &str, folder: &str) -> Result<()> {
        let reply = self
            .agent
            .post(self.url(&format!("/files/{}/move", encode(name))))
            .header("Authorization", self.auth())
            .send_json(serde_json::json!({ "folder": folder }));
        self.check_change(reply)?
            .with_context(|| format!("{name} is not in the vault"))?;
        Ok(())
    }

    /// Downloads one version. The caller has to compare the checksum.
    pub fn download(&self, name: &str, version: u32, to: &mut dyn Write) -> Result<()> {
        let path = format!("/files/{}/versions/{version}/content", encode(name));
        let reply = self
            .agent
            .get(self.url(&path))
            .header("Authorization", self.auth())
            .call();
        let body = self
            .check(reply)?
            .with_context(|| format!("{name} v{version} is not in the vault"))?;
        io::copy(&mut body.into_reader(), to).with_context(|| format!("downloading {name}"))?;
        Ok(())
    }

    /// For a file that is known to be in the vault. `None` from a server that can't replace versions.
    pub fn overwritable(&self, name: &str) -> Result<Option<Overwritable>> {
        self.get(&format!("/files/{}/overwrite", encode(name)))
    }

    /// Adds a file that was put into the vault folder, into the vault folder it lies in.
    pub fn add_dropped(
        &self,
        name: &str,
        folder: &str,
        checksum: vault::Checksum,
        content: &Path,
    ) -> Result<Version> {
        let header = serde_json::json!({ "checksum": checksum, "folder": folder });
        let mut line = serde_json::to_vec(&header)?;
        line.push(b'\n');
        let file = File::open(content).with_context(|| format!("opening {}", content.display()))?;
        let answer = self.patience.for_upload(file.metadata()?.len());
        let mut body = line.chain(file);
        let reply = self
            .agent
            .post(self.url(&format!("/files/{}/add-dropped", encode(name))))
            .config()
            .timeout_per_read(Some(answer))
            .build()
            .header("Authorization", self.auth())
            .header("Content-Type", "application/octet-stream")
            .send(SendBody::from_reader(&mut body));
        parse(self.check_change(reply)?.context(TOO_OLD_TO_ADD)?).context(UNSURE)
    }

    /// Empty from a server that knows of no jobs.
    pub fn jobs(&self) -> Result<Vec<Job>> {
        Ok(self.get("/jobs")?.unwrap_or_default())
    }

    /// "take", "renew", "skipped" or "failed".
    pub fn job(&self, id: i64, what: &str, message: Option<&str>) -> Result<Job> {
        let request = self
            .agent
            .post(self.url(&format!("/jobs/{id}/{what}")))
            .header("Authorization", self.auth());
        let reply = match message {
            Some(message) => request.send_json(serde_json::json!({ "message": message })),
            None => request.send_empty(),
        };
        let reply = self
            .check_change(reply)?
            .with_context(|| format!("there is no job {id}"))?;
        parse(reply)
    }

    pub fn finish_job(&self, id: i64, name: &str, content: &Path) -> Result<Export> {
        let file = File::open(content).with_context(|| format!("opening {}", content.display()))?;
        let (checksum, size) = vault::Checksum::of(&file)?;
        let mut line =
            serde_json::to_vec(&serde_json::json!({ "name": name, "checksum": checksum }))?;
        line.push(b'\n');
        let file = File::open(content).with_context(|| format!("opening {}", content.display()))?;
        let mut body = line.chain(file);
        let reply = self
            .agent
            .post(self.url(&format!("/jobs/{id}/done")))
            .config()
            .timeout_per_read(Some(self.patience.for_upload(size)))
            .build()
            .header("Authorization", self.auth())
            .header("Content-Type", "application/octet-stream")
            .send(SendBody::from_reader(&mut body));
        let reply = self
            .check_change(reply)?
            .with_context(|| format!("there is no job {id}"))?;
        parse(reply).context(UNSURE)
    }

    /// Newest first. Empty from a server that knows of none.
    pub fn exports(&self, name: &str) -> Result<Vec<Export>> {
        let path = format!("/files/{}/exports", encode(name));
        Ok(self.get(&path)?.unwrap_or_default())
    }

    pub fn download_export(&self, id: i64, to: &mut dyn Write) -> Result<()> {
        let reply = self
            .agent
            .get(self.url(&format!("/exports/{id}/content")))
            .header("Authorization", self.auth())
            .call();
        let body = self
            .check(reply)?
            .with_context(|| format!("there is no export {id}"))?;
        io::copy(&mut body.into_reader(), to).context("downloading the export")?;
        Ok(())
    }

    pub fn upload(
        &self,
        name: &str,
        action: &str,
        header: &UploadHeader,
        content: &Path,
    ) -> Result<Version> {
        let mut line = serde_json::to_vec(header)?;
        line.push(b'\n');
        let file = File::open(content).with_context(|| format!("opening {}", content.display()))?;
        let answer = self.patience.for_upload(file.metadata()?.len());
        let mut body = line.chain(file);
        self.post(name, action, SendBody::from_reader(&mut body), answer)
    }
}

impl Source for Client {
    fn history(&self, name: &str) -> Result<Vec<Version>> {
        self.need(name, &format!("/files/{}/versions", encode(name)))
    }

    fn read(&self, name: &str, version: &Version, to: &mut dyn Write) -> Result<()> {
        self.download(name, version.number, to)
    }
}

/// Failures that happen before there is a connection to send anything on.
fn never_sent(error: &ureq::Error) -> bool {
    match error {
        ureq::Error::Timeout(Timeout::Resolve | Timeout::Connect)
        | ureq::Error::HostNotFound
        | ureq::Error::ConnectionFailed
        | ureq::Error::BadUri(_) => true,
        ureq::Error::Io(e) => e.kind() == io::ErrorKind::ConnectionRefused,
        _ => false,
    }
}

/// Every answer goes through here, so that nothing the server says is turned into a path on this
/// computer before it has been looked at.
fn parse<T: DeserializeOwned + Trusted>(body: Body) -> Result<T> {
    let answer: T = serde_json::from_reader(io::BufReader::new(body.into_reader()))
        .context("the server's answer made no sense; it may be a different version")?;
    answer.trusted()
}

/// The steps a file can go. Only shown, and sent back by number, so nothing in them is trusted.
#[derive(serde::Deserialize)]
#[serde(transparent)]
struct Steps(Vec<Value>);

impl Trusted for Steps {
    fn trusted(self) -> Result<Self> {
        Ok(self)
    }
}

/// What an answer must pass before it is used. A new kind of answer can't be read without saying
/// what that is.
pub trait Trusted: Sized {
    fn trusted(self) -> Result<Self>;
}

/// The vault's own rules for names, which keep a path inside the folder it is joined to. The server
/// applies them too, and is not taken at its word.
fn safe(mut file: FileInfo) -> Result<FileInfo> {
    // The top folder is an empty text. Otherwise no part is empty, so none starts with a slash.
    let parts = (!file.folder.is_empty()).then(|| file.folder.split('/'));
    let parts = parts.into_iter().flatten();
    std::iter::once(file.name.as_str())
        .chain(parts)
        .try_for_each(vault::check_name)
        .map_err(|e| {
            anyhow!("the server sent a file that can't be kept on this computer, so it was left out: {e}")
        })?;
    file.former_names
        .retain(|name| vault::check_name(name).is_ok());
    Ok(file)
}

impl Trusted for FileInfo {
    fn trusted(self) -> Result<Self> {
        safe(self)
    }
}

/// A list without the entries that aren't safe, and what was wrong with those.
struct Listed(Vec<FileInfo>, Vec<String>);

impl<'de> Deserialize<'de> for Listed {
    fn deserialize<D: serde::Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        Ok(Self(Vec::deserialize(from)?, Vec::new()))
    }
}

impl Trusted for Listed {
    fn trusted(self) -> Result<Self> {
        let (mut files, mut refused) = (Vec::new(), self.1);
        for file in self.0 {
            match safe(file) {
                Ok(file) => files.push(file),
                Err(e) => refused.push(format!("{e:#}")),
            }
        }
        Ok(Self(files, refused))
    }
}

/// One bad entry must not hide the others.
impl Trusted for Vec<FileInfo> {
    fn trusted(self) -> Result<Self> {
        Ok(Listed(self, Vec::new()).trusted()?.0)
    }
}

/// The vault's folders, without those that can't be kept here, and what was wrong with those.
#[derive(Deserialize)]
#[serde(transparent)]
struct Folders(Vec<String>);

impl Trusted for Folders {
    fn trusted(self) -> Result<Self> {
        Ok(self)
    }
}

/// These hold no paths. Names among them are only ever used to ask the server about a file, and
/// the answer to that is looked at.
macro_rules! without_paths {
    ($($kind:ty),*) => {$(
        impl Trusted for $kind {
            fn trusted(self) -> Result<Self> {
                Ok(self)
            }
        }
    )*};
}
// Thrown away unread.
without_paths!(serde::de::IgnoredAny);
without_paths!(
    Actor,
    Card,
    Overwritable,
    SignedIn,
    Version,
    Job,
    Vec<Job>,
    Export,
    Vec<Export>,
    Vec<Version>,
    Vec<UsedVersion>
);

/// Percent-encodes one part of a path.
fn encode(text: &str) -> String {
    let mut encoded = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            encoded.push(byte as char);
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

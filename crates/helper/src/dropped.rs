//! Files that are put into the vault folder in File Explorer are added to the vault by themselves.
//!
//! Nothing local is ever changed but the read-only attribute, and that only once the server has
//! confirmed that it holds exactly what is in the file. What lay in the folder before this was
//! switched on is remembered and left alone.
//!
//! The program by the clock is told things, and asked before a lot is added, through small files
//! beside the settings file.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, UNIX_EPOCH};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use vault::{Checksum, FileInfo, FileKind};

use crate::client::Client;
use crate::explorer::{FORMER_NOTICE, ordinary};
use crate::settings::{Settings, write_whole};

/// Asked first when there are more files at once than this, or more bytes.
const MANY_FILES: usize = 100;
const MANY_BYTES: u64 = 1 << 30;
/// What a refusal is tried again after. A file that changes is tried again at once.
const TRY_AGAIN: Duration = Duration::from_secs(300);
/// How long results are collected while there is still more to come.
const REPORT_AFTER: Duration = Duration::from_secs(60);

const HIDDEN: u32 = 0x2;
const SYSTEM: u32 = 0x4;
const SHARE_ONLY_READING: u32 = 0x1;

/// Size and time written, which a rename or a move keeps.
type Mark = (u64, u64);

/// What has to outlast the program.
#[derive(Default, Serialize, Deserialize)]
struct State {
    /// The vault folder and the server all of this is about. What was to go to one vault must not
    /// reach another, so it starts over when either differs.
    folder: PathBuf,
    server: String,
    /// What is left alone, by its place in the folder in lower case, with what the file there was
    /// like, so that it is known again where it is moved to.
    left: BTreeMap<String, Mark>,
    /// The names the vault had when it was last heard from, in lower case.
    known: BTreeSet<String>,
    /// Uploads that were begun and not yet seen through, with the checksum of what was sent.
    pending: BTreeMap<String, Checksum>,
    /// What has been said about a file, so that it is said once.
    told: BTreeMap<String, String>,
    /// Files that there was a question about, and the answer was yes.
    approved: BTreeSet<String>,
    asked: Option<Question>,
}

/// Whether so much should be added. Written for the program by the clock to show.
#[derive(Clone, Serialize, Deserialize)]
struct Question {
    id: u64,
    text: String,
    files: BTreeMap<String, Mark>,
}

#[derive(Deserialize)]
struct Answer {
    id: u64,
    yes: bool,
}

#[derive(Serialize, Deserialize)]
struct Notice {
    text: String,
}

/// A file that the vault doesn't have.
struct Found {
    path: PathBuf,
    /// Its place in the vault folder in lower case.
    key: String,
    size: u64,
    written: u64,
}

impl Found {
    fn mark(&self) -> Mark {
        (self.size, self.written)
    }
}

/// The files of the vault, as the last look at it found them.
pub struct Listing<'a> {
    pub client: &'a Client,
    pub files: &'a [FileInfo],
}

pub struct Adder {
    settings: PathBuf,
    /// How long a file has to stay as it is.
    settle: Duration,
    state: Option<State>,
    /// Size and time written, and since when they have been that.
    seen: HashMap<String, (u64, u64, Instant)>,
    /// When a new file last appeared.
    newest: Instant,
    /// Places that are left alone and have had no file, and since when.
    gone: HashMap<String, Instant>,
    /// Files that didn't go, as they were then, and when they are next tried.
    refused: HashMap<String, (u64, u64, Instant)>,
    added: Vec<String>,
    problems: Vec<String>,
    reporting_since: Option<Instant>,
    told_waiting: bool,
}

impl Adder {
    pub fn new(settings: &Path, settle: Duration) -> Self {
        Self {
            settings: settings.to_owned(),
            settle,
            state: None,
            seen: HashMap::new(),
            newest: Instant::now(),
            gone: HashMap::new(),
            refused: HashMap::new(),
            added: Vec::new(),
            problems: Vec::new(),
            reporting_since: None,
            told_waiting: false,
        }
    }

    fn beside(&self, what: &str) -> PathBuf {
        self.settings.with_extension(what)
    }

    /// Switched off, what appears is nobody's concern. Switched on again, it starts over, so that
    /// what was put there meanwhile is left alone.
    pub fn off(&mut self) {
        self.state = None;
        self.seen.clear();
        for what in ["added.json", "ask.json", "answer.json"] {
            let _ = fs::remove_file(self.beside(what));
        }
    }

    /// One look at the folder. `vault` is `None` while signed out or while the server can't be
    /// reached, and then `why` says which.
    pub fn pass(
        &mut self,
        settings: &Settings,
        vault: Option<Listing>,
        why: &str,
    ) -> Result<Vec<String>> {
        let root = &settings.folder;
        if !root.is_dir() {
            return Ok(Vec::new());
        }
        let found = walk(root)?;
        let server = settings.server.trim_end_matches('/');
        let ours = |state: &State| state.folder == *root && state.server == server;
        let kept = match self.state.take() {
            Some(state) => Some(state),
            None => self.load()?,
        };
        let mut state = match kept {
            Some(state) if ours(&state) => state,
            _ => {
                self.start_over();
                first(root, server, &found)
            }
        };
        if let Some(vault) = &vault {
            state.known = vault
                .files
                .iter()
                .flat_map(|file| std::iter::once(&file.name).chain(&file.former_names))
                .map(|name| name.to_lowercase())
                .collect();
        }
        let done = self.look(settings, &mut state, found, vault, why);
        // Kept whatever happened, because it says what is under way.
        let saved = save(&self.beside("added.json"), &state);
        self.state = Some(state);
        saved?;
        done
    }

    fn load(&self) -> Result<Option<State>> {
        let path = self.beside("added.json");
        let text = match fs::read(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e).with_context(|| format!("reading {}", path.display())),
        };
        let state = serde_json::from_slice(&text).ok();
        if state.is_none() {
            // Starting over leaves alone whatever is there, so a file may be waiting for nothing.
            self.tell(
                "The list of files waiting to be added to the vault was damaged, so it was started again. \
                 Files in the vault folder that are not in the vault yet have to be added by hand: \
                 right-click them and choose PDMLite, Check in.",
            )?;
        }
        Ok(state)
    }

    /// Forgets what was under way, which was about another folder or another vault.
    fn start_over(&mut self) {
        self.seen.clear();
        self.gone.clear();
        self.refused.clear();
        self.added.clear();
        self.problems.clear();
        self.reporting_since = None;
        self.told_waiting = false;
        for what in ["ask.json", "answer.json"] {
            let _ = fs::remove_file(self.beside(what));
        }
    }

    /// Moves what is remembered about a place along with its file, and forgets a place that has
    /// been empty for a while. SOLIDWORKS takes a file away for a moment when it saves.
    fn follow_left(&mut self, root: &Path, state: &mut State, files: &[Found]) {
        let gone = self.follow(root, &mut state.left, files);
        self.gone.retain(|key, _| gone.contains(key));
        for key in gone {
            let since = *self.gone.entry(key.clone()).or_insert_with(Instant::now);
            if since.elapsed() >= self.settle {
                state.left.remove(&key);
                self.gone.remove(&key);
            }
        }
        // What is being asked about stays held where it is moved to.
        if let Some(question) = &mut state.asked {
            self.follow(root, &mut question.files, files);
        }
    }

    /// A file that left its place for one that hasn't been seen before was renamed or moved. A
    /// copy made while it was there is a file of its own. Gives the places that are left empty.
    fn follow(
        &self,
        root: &Path,
        places: &mut BTreeMap<String, Mark>,
        files: &[Found],
    ) -> HashSet<String> {
        let mut gone = HashSet::new();
        let mut empty = Vec::new();
        for (key, mark) in places.iter_mut() {
            match fs::symlink_metadata(root.join(key)) {
                // As it is now, so that it is known again after it has been worked on.
                Ok(about) if about.is_file() => *mark = mark_of(&about),
                _ => empty.push((key.clone(), *mark)),
            }
        }
        for (key, mark) in empty {
            let name = name_of(Path::new(&key));
            let mut there = files.iter().filter(|f| {
                f.mark() == mark
                    && !places.contains_key(&f.key)
                    && !self.seen.contains_key(&f.key)
                    && ordinary(&f.path)
            });
            // Of several alike, the one with the same name, as when a whole folder is renamed.
            let first = there.next();
            let same_name = |f: &&Found| name_of(Path::new(&f.key)) == name;
            let found = match first {
                Some(f) if !same_name(&f) => there.find(same_name).or(first),
                other => other,
            };
            match found {
                Some(found) => {
                    places.remove(&key);
                    places.insert(found.key.clone(), mark);
                }
                None => {
                    gone.insert(key);
                }
            }
        }
        gone
    }

    fn look(
        &mut self,
        settings: &Settings,
        state: &mut State,
        found: Walked,
        vault: Option<Listing>,
        why: &str,
    ) -> Result<Vec<String>> {
        let mut problems = Vec::new();
        if let Some(vault) = &vault {
            self.finish_pending(settings, state, vault, &mut problems)?;
        }
        let present: HashSet<&String> = found.files.iter().map(|f| &f.key).collect();
        state.told.retain(|key, _| present.contains(key));
        state.approved.retain(|key| present.contains(key));
        self.seen.retain(|key, _| present.contains(key));
        self.refused.retain(|key, _| present.contains(key));

        self.follow_left(&settings.folder, state, &found.files);
        // Before the files are gone through, so that the answer counts for this look.
        if vault.is_some() {
            self.answer(state)?;
        }
        let mut new = Vec::new();
        let mut clashes = Vec::new();
        for file in found.files {
            if state.left.contains_key(&file.key) {
                continue;
            }
            // Vault files and their copies are placeholders or are where the vault has them.
            if !ordinary(&file.path) {
                continue;
            }
            // SOLIDWORKS has it, so the add-in reads and stores it.
            let name = name_of(&file.path);
            if FileKind::of(&name) != FileKind::Other && found.locks.contains(&lock_of(&file.path))
            {
                state.left.insert(file.key.clone(), file.mark());
                continue;
            }
            if state.known.contains(&name.to_lowercase()) {
                clashes.push(file);
                continue;
            }
            // An empty file is one that is about to be written or named.
            if file.size == 0 {
                continue;
            }
            match self.seen.get(&file.key) {
                Some((size, written, _)) if (*size, *written) == (file.size, file.written) => {}
                known => {
                    if known.is_none() {
                        self.newest = Instant::now();
                    }
                    let now = (file.size, file.written, Instant::now());
                    self.seen.insert(file.key.clone(), now);
                }
            }
            new.push(file);
        }
        if let Some(vault) = &vault {
            self.clash(settings, state, clashes, vault)?;
        }

        let Some(vault) = vault else {
            if !new.is_empty() && !self.told_waiting {
                let files = count(new.len(), "new file");
                self.tell(&format!(
                    "{files} in the vault folder will be added to the vault later: {why}."
                ))?;
                self.told_waiting = true;
            }
            return Ok(problems);
        };
        self.told_waiting = false;

        let quiet = self.newest.elapsed() >= self.settle;
        let held: BTreeSet<String> = match &state.asked {
            Some(question) => question.files.keys().cloned().collect(),
            None => BTreeSet::new(),
        };
        let open: Vec<&Found> = new
            .iter()
            .filter(|f| !state.approved.contains(&f.key) && !held.contains(&f.key))
            .collect();
        let bytes: u64 = open.iter().map(|f| f.size).sum();
        let many = open.len() > MANY_FILES || bytes > MANY_BYTES;
        if many && quiet && state.asked.is_none() {
            let question = Question {
                id: now_id(),
                text: format!(
                    "{} ({}) were put into the vault folder. Add them to the vault?\n\nChoose Cancel to leave them where they are, outside the vault.",
                    count(open.len(), "file"),
                    size_said(bytes)
                ),
                files: open.iter().map(|f| (f.key.clone(), f.mark())).collect(),
            };
            save(&self.beside("ask.json"), &question)?;
            state.asked = Some(question);
        }

        let mut waiting = false;
        for file in new {
            let asked = state
                .asked
                .as_ref()
                .is_some_and(|q| q.files.contains_key(&file.key));
            // While there is much, nothing goes before the question about it.
            if asked || (many && !state.approved.contains(&file.key)) || !quiet {
                waiting |= !asked;
                continue;
            }
            let settled = self
                .seen
                .get(&file.key)
                .is_some_and(|(_, _, since)| since.elapsed() >= self.settle);
            if !settled {
                waiting = true;
                continue;
            }
            let refused = self
                .refused
                .get(&file.key)
                .is_some_and(|(size, written, next)| {
                    (*size, *written) == (file.size, file.written) && Instant::now() < *next
                });
            if !refused {
                self.add(settings, state, &file, vault.client, &mut problems)?;
            }
        }
        self.report(waiting)?;
        Ok(problems)
    }

    /// Sees through what was begun before the program or the server stopped.
    fn finish_pending(
        &mut self,
        settings: &Settings,
        state: &mut State,
        vault: &Listing,
        problems: &mut Vec<String>,
    ) -> Result<()> {
        for (key, sent) in state.pending.clone() {
            let path = settings.folder.join(&key);
            let name = name_of(&path);
            let folder = settings.vault_folder(&path).unwrap_or_default();
            let stored = vault.files.iter().find(|f| {
                f.name.to_lowercase() == name.to_lowercase()
                    && f.folder.to_lowercase() == folder.to_lowercase()
            });
            // Not stored: it is added like any other.
            if let Some(file) = stored.filter(|_| path.is_file()) {
                let history: Vec<vault::Version> =
                    working::Source::history(vault.client, &file.name)?;
                if history
                    .first()
                    .is_some_and(|latest| latest.checksum == sent)
                {
                    if file.checkout.is_none() {
                        self.protect(&name, &path, sent, problems);
                    }
                    self.added.push(file.name.clone());
                    self.reporting_since.get_or_insert_with(Instant::now);
                }
            }
            state.pending.remove(&key);
        }
        Ok(())
    }

    /// A name the vault already has, anywhere, is neither added nor renamed. Its own copies are
    /// where the vault has them, or are read-only.
    fn clash(
        &mut self,
        settings: &Settings,
        state: &mut State,
        found: Vec<Found>,
        vault: &Listing,
    ) -> Result<()> {
        for file in found {
            let name = name_of(&file.path).to_lowercase();
            let Some(known) = vault.files.iter().find(|f| {
                std::iter::once(&f.name)
                    .chain(&f.former_names)
                    .any(|n| n.to_lowercase() == name)
            }) else {
                continue;
            };
            let folder = settings.vault_folder(&file.path).unwrap_or_default();
            let at_home = folder.to_lowercase() == known.folder.to_lowercase();
            let copy = fs::metadata(&file.path).is_ok_and(|a| a.permissions().readonly());
            if at_home || copy || state.told.contains_key(&file.key) {
                continue;
            }
            let place = match known.folder.as_str() {
                "" => "at the top of the vault".to_owned(),
                folder => format!("in {folder}"),
            };
            let said = format!(
                "{} was not added: the vault already has that name, {} {place}.",
                shown(settings, &file.path),
                known.name
            );
            self.problems.push(said.clone());
            self.reporting_since.get_or_insert_with(Instant::now);
            state.told.insert(file.key, said);
        }
        Ok(())
    }

    fn answer(&mut self, state: &mut State) -> Result<()> {
        let Some(question) = &state.asked else {
            return Ok(());
        };
        let path = self.beside("answer.json");
        let answer = fs::read(&path)
            .ok()
            .and_then(|text| serde_json::from_slice::<Answer>(&text).ok());
        match answer {
            Some(answer) if answer.id == question.id => {
                if answer.yes {
                    state.approved.extend(question.files.keys().cloned());
                } else {
                    state.left.extend(question.files.clone());
                }
                state.asked = None;
                let _ = fs::remove_file(&path);
                let _ = fs::remove_file(self.beside("ask.json"));
            }
            _ if !self.beside("ask.json").exists() => save(&self.beside("ask.json"), question)?,
            _ => {}
        }
        Ok(())
    }

    fn add(
        &mut self,
        settings: &Settings,
        state: &mut State,
        file: &Found,
        client: &Client,
        problems: &mut Vec<String>,
    ) -> Result<()> {
        // Still being written. Shared like this, the opening fails while anyone may write to it.
        if open_unwritten(&file.path).is_err() {
            return Ok(());
        }
        let name = name_of(&file.path);
        let Some(folder) = settings.vault_folder(&file.path) else {
            return Ok(());
        };
        let Ok(checksum) = working::checksum(&file.path) else {
            return Ok(());
        };
        // Written down first, so that a stop at any later moment can be seen through.
        state.pending.insert(file.key.clone(), checksum);
        save(&self.beside("added.json"), state)?;
        let shown = shown(settings, &file.path);
        match client.add_dropped(&name, &folder, checksum, &file.path) {
            Ok(version) if version.checksum == checksum => {
                self.protect(&shown, &file.path, checksum, problems);
                state.pending.remove(&file.key);
                state.told.remove(&file.key);
                state.approved.remove(&file.key);
                state.known.insert(name.to_lowercase());
                self.added.push(name);
                self.reporting_since.get_or_insert_with(Instant::now);
            }
            Ok(_) => problems.push(format!("{shown}: the server stored something else")),
            // It may have been stored all the same; the next look tells, and sends it again if not.
            Err(e) if crate::client::unsure(&e) => {
                let next = Instant::now() + self.settle * 3;
                self.refused
                    .insert(file.key.clone(), (file.size, file.written, next));
                problems.push(format!("{shown}: {e:#}"));
            }
            Err(e) => {
                state.pending.remove(&file.key);
                // A file that changed on the way up is refused by its checksum, and goes again.
                let changed = working::checksum(&file.path).ok() != Some(checksum);
                let said = format!("{shown} was not added: {e:#}.");
                if !changed {
                    let next = Instant::now() + TRY_AGAIN;
                    self.refused
                        .insert(file.key.clone(), (file.size, file.written, next));
                    if state.told.get(&file.key) != Some(&said) {
                        self.problems.push(said.clone());
                        self.reporting_since.get_or_insert_with(Instant::now);
                        state.told.insert(file.key.clone(), said.clone());
                    }
                }
                problems.push(said);
            }
        }
        Ok(())
    }

    /// Makes a stored file read-only, unless it is no longer what was stored.
    fn protect(&mut self, shown: &str, path: &Path, stored: Checksum, problems: &mut Vec<String>) {
        // Held while it is looked at, so that nothing is written in between.
        let held = open_unwritten(path);
        let same = held.is_ok() && working::checksum(path).ok() == Some(stored);
        let done = same && working::set_writable(path, false).is_ok();
        if !done {
            let said = format!(
                "{shown} was added, but changed meanwhile. The vault has it as it was; check it out to add the changes."
            );
            self.problems.push(said.clone());
            self.reporting_since.get_or_insert_with(Instant::now);
            problems.push(said);
        }
    }

    /// One notification for what belongs together.
    fn report(&mut self, waiting: bool) -> Result<()> {
        let Some(since) = self.reporting_since else {
            return Ok(());
        };
        if waiting && since.elapsed() < REPORT_AFTER {
            return Ok(());
        }
        let mut lines = Vec::new();
        if !self.added.is_empty() {
            lines.push(format!(
                "{} added to the vault.",
                count(self.added.len(), "file")
            ));
        }
        lines.append(&mut self.problems);
        self.added.clear();
        self.reporting_since = None;
        if lines.is_empty() {
            return Ok(());
        }
        self.tell(&lines.join("\n"))
    }

    /// Adds to what the program by the clock has yet to show.
    pub(crate) fn tell(&self, text: &str) -> Result<()> {
        let path = self.beside("tell.json");
        let unread = fs::read(&path)
            .ok()
            .and_then(|old| serde_json::from_slice::<Notice>(&old).ok());
        let text = match unread {
            Some(unread) => format!("{}\n{text}", unread.text),
            None => text.to_owned(),
        };
        save(&path, &Notice { text })
    }
}

/// What lies in the folder when this is switched on is left alone.
fn first(root: &Path, server: &str, found: &Walked) -> State {
    let mut state = State {
        folder: root.to_owned(),
        server: server.to_owned(),
        ..State::default()
    };
    for file in found.files.iter().filter(|f| ordinary(&f.path)) {
        state.left.insert(file.key.clone(), file.mark());
    }
    state
}

struct Walked {
    files: Vec<Found>,
    /// The lock files there are, by their whole path in lower case.
    locks: HashSet<String>,
}

fn walk(root: &Path) -> Result<Walked> {
    let mut walked = Walked {
        files: Vec::new(),
        locks: HashSet::new(),
    };
    let mut folders = vec![root.to_owned()];
    while let Some(folder) = folders.pop() {
        let entries =
            fs::read_dir(&folder).with_context(|| format!("reading {}", folder.display()))?;
        for entry in entries {
            let path = entry?.path();
            // One that is gone already is not looked for. Links could lead anywhere.
            let Ok(about) = fs::symlink_metadata(&path) else {
                continue;
            };
            let name = name_of(&path).to_lowercase();
            if about.is_file() && name.starts_with("~$") {
                walked.locks.insert(path.to_string_lossy().to_lowercase());
                continue;
            }
            if about.file_attributes() & (HIDDEN | SYSTEM) != 0 || name.starts_with("~$") {
                continue;
            }
            if about.is_dir() {
                folders.push(path);
            } else if about.is_file() && !passing(&name) {
                let (size, written) = mark_of(&about);
                let key = path.strip_prefix(root)?.to_string_lossy().to_lowercase();
                walked.files.push(Found {
                    key,
                    size,
                    written,
                    path,
                });
            }
        }
    }
    walked.files.sort_by(|a, b| a.key.cmp(&b.key));
    Ok(walked)
}

fn mark_of(about: &fs::Metadata) -> Mark {
    let written = about.modified().ok();
    let written = written.and_then(|at| at.duration_since(UNIX_EPOCH).ok());
    (about.len(), written.map_or(0, |at| at.as_nanos() as u64))
}

/// Names of files that come and go, or are Windows' own. `name` is in lower case.
fn passing(name: &str) -> bool {
    const ENDINGS: [&str; 7] = [
        ".tmp",
        ".temp",
        ".crdownload",
        ".part",
        ".partial",
        ".bak",
        ".swp",
    ];
    // ".tmp…" is how PDMLite's own downloads are called until they are whole.
    ENDINGS.iter().any(|end| name.ends_with(end))
        || name.starts_with(".tmp")
        || name == "thumbs.db"
        || name == "desktop.ini"
        || name == FORMER_NOTICE.to_lowercase()
}

fn open_unwritten(path: &Path) -> std::io::Result<File> {
    OpenOptions::new()
        .read(true)
        .share_mode(SHARE_ONLY_READING)
        .open(path)
}

fn lock_of(path: &Path) -> String {
    let mut lock = OsString::from("~$");
    lock.push(path.file_name().unwrap_or_default());
    path.with_file_name(lock).to_string_lossy().to_lowercase()
}

fn name_of(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

/// How a file is named to k: its place in the vault folder.
fn shown(settings: &Settings, path: &Path) -> String {
    let inside = path.strip_prefix(&settings.folder).unwrap_or(path);
    inside.to_string_lossy().into_owned()
}

fn count(number: usize, what: &str) -> String {
    let plural = if number == 1 { "" } else { "s" };
    format!("{number} {what}{plural}")
}

fn size_said(bytes: u64) -> String {
    match bytes {
        n if n >= 1 << 30 => format!("{:.1} GB", n as f64 / f64::from(1 << 30)),
        n => format!("{} MB", n.div_ceil(1 << 20)),
    }
}

/// Tells one question from the next.
fn now_id() -> u64 {
    let now = std::time::SystemTime::now().duration_since(UNIX_EPOCH);
    now.map_or(0, |at| at.as_millis() as u64)
}

/// Written whole or not at all.
fn save(path: &Path, value: &impl Serialize) -> Result<()> {
    let partial = path.with_extension("new");
    write_whole(&partial, path, &serde_json::to_vec(value)?)
        .with_context(|| format!("saving {}", path.display()))
}

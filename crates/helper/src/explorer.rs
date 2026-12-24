//! The vault folder in File Explorer, built on the Windows feature behind OneDrive's files on
//! demand. Every file in the vault is listed, and is downloaded when something first opens it.
//!
//! Two rules keep work safe. A local file with content that isn't in the vault is never replaced,
//! moved or removed, and vault files can only be renamed or deleted while they are checked out,
//! which SOLIDWORKS does each time it saves.

use std::collections::{HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

use anyhow::{Context, Result, ensure};
use cloud_filter::error::{CResult, CloudErrorKind};
use cloud_filter::filter::{Request, SyncFilter, info, ticket};
use cloud_filter::metadata::{Metadata, MetadataExt};
use cloud_filter::placeholder::{ConvertOptions, PinState, Placeholder, UpdateOptions};
use cloud_filter::placeholder_create_info::PlaceholderCreateInfo;
use cloud_filter::properties::{ItemProperty, set_item_properties};
use cloud_filter::root::{
    Connection, HydrationType, PopulationType, SecurityId, Session, SyncRootId, SyncRootIdBuilder,
    SyncRootInfo,
};
use cloud_filter::utility::WriteAt;
use serde::{Deserialize, Serialize};
use vault::{Actor, Checksum, FileInfo, State, Version};
use windows_registry::LOCAL_MACHINE;
use working::Source;

use crate::client::Client;
use crate::dropped::{Adder, Listing};
use crate::settings::Settings;

const READ_ONLY: u32 = 0x1;
/// The right to change a file's sync details. Unlike the right to write, a read-only file gives it.
const WRITE_DAC: u32 = 0x0004_0000;
const DELETE: u32 = 0x0001_0000;
/// Shared like this by a handle that may delete, a file can't be written, renamed or removed by
/// anyone else.
const SHARE_ONLY_READING: u32 = 0x1;
/// Needed to open folders, and does no harm for files.
const BACKUP_SEMANTICS: u32 = 0x0200_0000;
const OPEN_REPARSE_POINT: u32 = 0x0020_0000;

/// Marks the folders made here, so that a folder made by the user is never cleaned up.
const FOLDER_MARK: &[u8] = b"folder";

/// Kept by Windows with each file: which version the file stands for.
#[derive(Serialize, Deserialize)]
struct Identity {
    name: String,
    version: u32,
    checksum: Checksum,
}

/// Answers Windows when a file is opened, renamed or deleted, or its space is wanted back.
struct Provider {
    client: Client,
    signed_out: bool,
}

/// Opens the sign-in window, if it is installed. A program that opens many files must not bring
/// up many windows, so it is asked at most every half minute; the window itself opens only once.
fn ask_to_sign_in() {
    static ASKED: Mutex<Option<Instant>> = Mutex::new(None);
    let Ok(mut asked) = ASKED.lock() else {
        return;
    };
    if asked.is_some_and(|at| at.elapsed() < Duration::from_secs(30)) {
        return;
    }
    if let Ok(me) = std::env::current_exe() {
        let window = me.with_file_name("PdmLite.Admin.exe");
        // Said to be nobody's wish, so that the window stays away for a while after Cancel.
        let by_itself = "--sign-in-by-itself";
        if window.is_file() && Command::new(window).arg(by_itself).spawn().is_ok() {
            *asked = Some(Instant::now());
        }
    }
}

impl Provider {
    fn send(&self, request: &Request, ticket: &ticket::FetchData) -> Result<()> {
        let identity: Identity = serde_json::from_slice(request.file_blob())?;
        // All of it is checked before any is handed over, so nothing ever opens a damaged file.
        let mut content = tempfile::tempfile()?;
        let mut to = Progress {
            to: &mut content,
            ticket,
            done: 0,
            size: request.file_size(),
        };
        self.client
            .download(&identity.name, identity.version, &mut to)?;
        content.rewind()?;
        let (checksum, size) = Checksum::of(&mut content)?;
        ensure!(
            checksum == identity.checksum && size == request.file_size(),
            "{} arrived damaged",
            identity.name
        );
        content.rewind()?;
        // Windows wants pieces in multiples of 4 KiB, except the last.
        let mut piece = vec![0; 1024 * 1024];
        let mut offset = 0;
        while offset < size {
            let length = (size - offset).min(piece.len() as u64) as usize;
            content.read_exact(&mut piece[..length])?;
            ticket.write_at(&piece[..length], offset)?;
            offset += length as u64;
        }
        Ok(())
    }
}

/// Tells Windows that a download is still going. It gives up after a minute of silence.
struct Progress<'a> {
    to: &'a mut File,
    ticket: &'a ticket::FetchData,
    done: u64,
    size: u64,
}

impl Write for Progress<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        const STEP: u64 = 1024 * 1024;
        let written = self.to.write(bytes)?;
        let before = self.done;
        self.done += written as u64;
        if before / STEP != self.done / STEP {
            // Only for show, so a failure here doesn't matter.
            let _ = self
                .ticket
                .report_progress(self.size, self.done.min(self.size));
        }
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.to.flush()
    }
}

/// Vault files are read-only unless they are checked out here.
fn protected(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|about| about.is_file() && about.permissions().readonly())
}

impl SyncFilter for Provider {
    fn fetch_data(
        &self,
        request: Request,
        ticket: ticket::FetchData,
        _: info::FetchData,
    ) -> CResult<()> {
        if self.signed_out {
            ask_to_sign_in();
            return Err(CloudErrorKind::NetworkUnavailable);
        }
        self.send(&request, &ticket).map_err(|e| {
            eprintln!("{}: {e:#}", request.path().display());
            CloudErrorKind::NetworkUnavailable
        })
    }

    fn delete(&self, request: Request, ticket: ticket::Delete, _: info::Delete) -> CResult<()> {
        if protected(&request.path()) {
            return Err(CloudErrorKind::AccessDenied);
        }
        ticket.pass().map_err(|_| CloudErrorKind::Unsuccessful)
    }

    fn rename(&self, request: Request, ticket: ticket::Rename, _: info::Rename) -> CResult<()> {
        if protected(&request.path()) {
            return Err(CloudErrorKind::AccessDenied);
        }
        ticket.pass().map_err(|_| CloudErrorKind::Unsuccessful)
    }

    /// "Free up space" in Explorer.
    fn dehydrate(
        &self,
        request: Request,
        ticket: ticket::Dehydrate,
        _: info::Dehydrate,
    ) -> CResult<()> {
        let path = request.path();
        let in_vault = || {
            let identity: Identity = serde_json::from_slice(request.file_blob()).ok()?;
            Some(protected(&path) && working::checksum(&path).ok()? == identity.checksum)
        };
        if in_vault() != Some(true) {
            return Err(CloudErrorKind::DehydrationDisallowed);
        }
        ticket.pass().map_err(|_| CloudErrorKind::Unsuccessful)
    }
}

/// What Windows knows about a local file.
struct Local {
    /// The version it stands for, if Windows is sure that nothing changed since.
    identity: Option<Identity>,
    /// Listed only: its content is not on this computer.
    online_only: bool,
    /// "Always keep on this device" or "Free up space", as chosen in Explorer.
    pin: PinState,
}

fn open_details(path: &Path, access: u32) -> io::Result<Placeholder> {
    let file = OpenOptions::new()
        .access_mode(access)
        .custom_flags(BACKUP_SEMANTICS | OPEN_REPARSE_POINT)
        .open(path)?;
    Ok(file.into())
}

fn local(path: &Path) -> Result<Local> {
    let details = open_details(path, 0)?;
    let Some(state) = details.state()? else {
        return Ok(Local {
            identity: None,
            online_only: false,
            pin: PinState::Unspecified,
        });
    };
    let info = details.info()?;
    let pin = info.as_ref().map(|info| info.pin_state());
    let blob = info.map(|info| info.blob().to_vec());
    Ok(Local {
        identity: blob
            .filter(|_| state.in_sync())
            .and_then(|blob| serde_json::from_slice(&blob).ok()),
        online_only: state.partial_on_disk(),
        pin: pin.unwrap_or(PinState::Unspecified),
    })
}

/// Opens a file so that nothing else can change it until the handle is closed, so that what is
/// looked at still holds when the in-sync mark is set. It doesn't ask to read, because Windows
/// downloads a listed file as soon as it is opened for that.
fn hold(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .access_mode(DELETE | WRITE_DAC)
        .share_mode(SHARE_ONLY_READING)
        .custom_flags(OPEN_REPARSE_POINT)
        .open(path)
}

/// Windows takes the in-sync mark from a file that is renamed or moved, also from one that is only
/// listed, and from then on refuses to update it. Gives the mark back, but only to a listed file that
/// holds nothing of its own. An error means that it was left as it is.
fn mend(path: &Path, versions: &[Version]) -> Result<()> {
    // Nearly every file is fine, and is not worth holding up.
    let state = open_details(path, 0)?.state()?;
    if !state.is_some_and(|s| s.partial_on_disk() && !s.in_sync()) {
        return Ok(());
    }
    let file = hold(path)?;
    let size = file.metadata()?.len();
    let mut details = Placeholder::from(file);
    let (state, info) = (details.state()?, details.info()?);
    // Anything written to a listed file makes it a whole local one, and a download cut short leaves
    // some of it behind. Neither gets past this.
    let empty = state.is_some_and(|s| s.partial_on_disk())
        && info
            .as_ref()
            .is_some_and(|i| i.on_disk_data_size() == 0 && i.modified_data_size() == 0);
    let identity = info.and_then(|i| serde_json::from_slice::<Identity>(i.blob()).ok());
    let as_listed = identity.is_some_and(|i| {
        versions
            .iter()
            .any(|v| (v.number, v.checksum, v.size) == (i.version, i.checksum, size))
    });
    ensure!(
        empty && as_listed,
        "Windows no longer counts it as in sync, and it may differ from the vault, so it was left alone"
    );
    details.mark_in_sync(true, None)?;
    Ok(())
}

/// Whether a file is one like any other, which Windows keeps no track of.
pub(crate) fn ordinary(path: &Path) -> bool {
    let state = open_details(path, 0).map(|details| details.state());
    matches!(state, Ok(Ok(None)))
}

/// Which version a local file is, if Windows keeps track of it. Reads no content, so it is quick.
pub fn tracked_version(path: &Path) -> Option<u32> {
    Some(local(path).ok()?.identity?.version)
}

/// Whether a file is only listed, with its content still on the server.
pub fn is_online_only(path: &Path) -> bool {
    local(path).is_ok_and(|local| local.online_only)
}

/// Everything about a file that decides what the folder shows.
struct Known {
    latest: u32,
    versions: Vec<Version>,
}

/// Left in a folder that was the vault folder and no longer is, so that nothing is put there in
/// the belief that it reaches the vault.
pub const FORMER_NOTICE: &str = "This folder is not the vault any more.txt";

/// Whether two paths are the same folder to Windows: neither capitals nor a slash more or less
/// make another one.
pub fn same_folder(a: &Path, b: &Path) -> bool {
    let tidy = |path: &Path| {
        let parts: PathBuf = path.components().collect();
        parts.to_string_lossy().to_lowercase()
    };
    tidy(a) == tidy(b)
}

/// Lets go of a vault folder that another one has taken the place of. What the program made there
/// goes, if it is empty. Everything of the user's stays where it is, with a note saying so.
pub fn retire(old: &Path, new: &Path) -> Result<()> {
    // Windows files the folder under its path, so a slash more would be another folder.
    let old: &Path = &old.components().collect::<PathBuf>();
    // The same folder written another way is still the vault folder, and is not to be touched.
    if same_folder(old, new) {
        return Ok(());
    }
    let lower = |path: &Path| PathBuf::from(path.to_string_lossy().to_lowercase());
    // Nothing is touched where the two overlap, and a folder that is gone needs nothing.
    let apart = !lower(old).starts_with(lower(new)) && !lower(new).starts_with(lower(old));
    let mut files = HashMap::new();
    let mut folders = Vec::new();
    let made: Vec<PathBuf> = if apart && old.is_dir() {
        walk(old, &mut files, &mut folders)?;
        // Asked before disconnecting, which takes the marks away.
        folders.iter().filter(|f| is_ours(f)).cloned().collect()
    } else {
        Vec::new()
    };
    // It may never have been connected, or be gone already.
    let _ = disconnect(old);
    if !apart || !old.is_dir() {
        return Ok(());
    }
    // Deepest first. Windows refuses to remove a folder that still has something in it.
    for folder in made.iter().rev() {
        let _ = fs::remove_dir(folder);
    }
    let note = format!(
        "PDMLite's vault folder is now {}.\r\n\r\nWhat is in this folder is NOT in the vault, and nothing put here gets there. Move anything you want to keep into the vault folder, and then delete this one.\r\n",
        new.display()
    );
    // At the top, and in what the program made and couldn't remove because something of the user's
    // is in it. The user's own folders are left exactly as they are.
    for folder in std::iter::once(old).chain(made.iter().map(PathBuf::as_path)) {
        if folder.is_dir() {
            // In a folder that takes no new files there is nothing to warn about.
            let _ = fs::write(folder.join(FORMER_NOTICE), &note);
        }
    }
    Ok(())
}

pub struct Folder {
    settings: Settings,
    client: Client,
    /// Files are only served while this exists.
    _connection: Connection<Provider>,
    /// By permanent ID. Versions never change, so they are only asked for when there is a new one.
    known: HashMap<String, Known>,
    /// Checksums of local files, kept while the size and time stay the same.
    sums: HashMap<PathBuf, (u64, SystemTime, Checksum)>,
    shown: HashMap<PathBuf, Vec<ItemProperty>>,
    /// The files of the vault at the last look at it.
    listed: Vec<FileInfo>,
}

fn root_id(folder: &Path) -> Result<SyncRootId> {
    // Named after the folder, so that two vault folders can exist side by side.
    let name = folder.to_string_lossy().to_lowercase();
    let (checksum, _) = Checksum::of(name.as_bytes())?;
    named(&checksum.to_string()[..16])
}

fn named(account: &str) -> Result<SyncRootId> {
    Ok(SyncRootIdBuilder::new("PDMLite")
        .user_security_id(SecurityId::current_user()?)
        .account_name(account)
        .build())
}

/// Takes out what this user has registered for the folder under another name, and says how many
/// there were. Earlier versions made the name from the path as it was typed, doubled slashes and
/// all, and Windows refuses to add one folder under a second name.
fn unregister_other_names(folder: &Path) -> Result<usize> {
    let ours = registered_name(folder)?;
    // All but the last part, which is the same for every folder of this user.
    let (user, _) = ours.rsplit_once('!').context("a name without parts")?;
    let same = |path: &Path| {
        let tidy: PathBuf = path.components().collect();
        tidy.to_string_lossy().to_lowercase() == folder.to_string_lossy().to_lowercase()
    };
    let all = LOCAL_MACHINE
        .open(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\SyncRootManager")?;
    let mut found = 0;
    for name in all.keys()? {
        let account = match name.rsplit_once('!') {
            Some((start, account)) if start == user && name != ours => account,
            _ => continue,
        };
        // A key left by a registration that failed has nothing in it.
        let Ok(roots) = all.open(format!(r"{name}\UserSyncRoots")) else {
            continue;
        };
        let here = roots
            .values()?
            .any(|(user, _)| roots.get_string(user).is_ok_and(|p| same(Path::new(&p))));
        // One that can't be taken out is left, and adding the folder then says if it is in the way.
        if here && named(account)?.unregister().is_ok() {
            found += 1;
        }
    }
    Ok(found)
}

/// The name Windows files the folder under in the registry.
pub fn registered_name(folder: &Path) -> Result<String> {
    Ok(root_id(folder)?
        .to_os_string()
        .to_string_lossy()
        .into_owned())
}

/// Held while folders are added to or taken out of File Explorer, by every PDMLite program of this
/// user. Windows' calls for it are not safe side by side: one of two made at the same moment can
/// fail with "No more data is available" (0x80070103).
pub fn registration_lock() -> Result<fs::File> {
    let place = std::env::var_os("LOCALAPPDATA").context("LOCALAPPDATA is not set")?;
    let folder = PathBuf::from(place).join("PDMLite");
    fs::create_dir_all(&folder).with_context(|| format!("creating {}", folder.display()))?;
    let path = folder.join("sync-roots.lock");
    let file = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .with_context(|| format!("opening {}", path.display()))?;
    file.lock()
        .with_context(|| format!("locking {}", path.display()))?;
    Ok(file)
}

/// Makes the folder ordinary again. Files that were only listed disappear from it.
pub fn disconnect(folder: &Path) -> Result<()> {
    let context = || format!("disconnecting {}", folder.display());
    let _one_at_a_time = registration_lock()?;
    let others = unregister_other_names(folder).with_context(context)?;
    match root_id(folder)?.unregister() {
        // There was only an earlier name, which is now gone.
        Err(_) if others > 0 => Ok(()),
        done => done.with_context(context),
    }
}

impl Folder {
    pub fn open(settings: Settings) -> Result<Self> {
        let root = &settings.folder;
        fs::create_dir_all(root).with_context(|| format!("creating {}", root.display()))?;
        remove_notices(root)?;
        // Registering again only refreshes the details.
        let info = SyncRootInfo::default()
            .with_display_name("PDMLite")
            .with_icon("%SystemRoot%\\system32\\imageres.dll,187")
            .with_version(env!("CARGO_PKG_VERSION"))
            .with_allow_pinning(true)
            .with_hydration_type(HydrationType::Full)
            .with_population_type(PopulationType::AlwaysFull)
            .with_item_property_definition(1, "State in the vault")?
            .with_item_property_definition(2, "Checked out")?
            .with_item_property_definition(3, "This copy")?
            .with_path(root)?;
        let one_at_a_time = registration_lock()?;
        unregister_other_names(root)
            .with_context(|| format!("replacing what {} was added as", root.display()))?;
        root_id(root)?
            .register(info)
            .with_context(|| format!("adding {} to File Explorer", root.display()))?;
        drop(one_at_a_time);
        let provider = Provider {
            client: Client::new(&settings.server, &settings.key),
            signed_out: settings.key.is_empty(),
        };
        let connection = Session::new()
            .connect(root, provider)
            .with_context(|| format!("connecting {}", root.display()))?;
        Ok(Self {
            client: Client::new(&settings.server, &settings.key),
            settings,
            _connection: connection,
            known: HashMap::new(),
            sums: HashMap::new(),
            shown: HashMap::new(),
            listed: Vec::new(),
        })
    }

    /// Brings the folder in line with the vault. Returns what didn't work, which is tried again
    /// next time: most often a file that is open in SOLIDWORKS.
    pub fn sync(&mut self) -> Result<Vec<String>> {
        // Signed out, the folder stays as it was left, and nothing is downloaded.
        if self.settings.key.is_empty() {
            return Ok(Vec::new());
        }
        let me = self.client.me()?;
        let (files, refused) = self.client.files_and_refused()?;
        let mut local_files = HashMap::<String, Vec<PathBuf>>::new();
        let mut folders = Vec::new();
        walk(&self.settings.folder, &mut local_files, &mut folders)?;

        let mut problems = refused;
        for file in &files {
            // Under a name it had before, it still has to be renamed here.
            let here = std::iter::once(&file.name)
                .chain(&file.former_names)
                .find_map(|name| local_files.remove(&name.to_lowercase()));
            if let Err(e) = self.sync_file(file, here.unwrap_or_default(), &me) {
                problems.push(format!("{}: {e:#}", file.name));
            }
        }
        // What is left isn't in the vault. Only entries without content go: the rest is k's.
        for path in local_files.into_values().flatten() {
            if local(&path).is_ok_and(|local| local.online_only) {
                let gone =
                    working::set_writable(&path, true).and_then(|()| Ok(fs::remove_file(&path)?));
                if let Err(e) = gone {
                    problems.push(format!("{}: {e:#}", path.display()));
                }
            }
        }
        // Deepest first. Windows refuses to remove a folder that still has something in it.
        for folder in folders.iter().rev() {
            let wanted = files
                .iter()
                .any(|file| self.settings.place_for(&file.folder).starts_with(folder));
            if !wanted && is_ours(folder) {
                let _ = fs::remove_dir(folder);
            }
        }
        self.listed = files;
        Ok(problems)
    }

    /// Adds what has been put into the folder. `trouble` is why the vault couldn't be looked at
    /// just now, if it couldn't.
    pub fn add_dropped(&self, adder: &mut Adder, trouble: Option<&str>) -> Result<Vec<String>> {
        let listing = trouble.is_none().then(|| Listing {
            client: &self.client,
            files: &self.listed,
        });
        adder.pass(&self.settings, listing, trouble.unwrap_or_default())
    }

    fn sync_file(&mut self, file: &FileInfo, here: Vec<PathBuf>, me: &Actor) -> Result<()> {
        if self.known.get(&file.uid).map(|known| known.latest) != Some(file.latest_version) {
            let versions = self.client.history(&file.name)?;
            let latest = file.latest_version;
            self.known
                .insert(file.uid.clone(), Known { latest, versions });
        }
        let versions = &self.known[&file.uid].versions;
        let latest = versions.first().context("it has no versions")?.clone();
        let here_checked_out = file
            .checkout
            .as_ref()
            .is_some_and(|c| c.computer == me.computer);
        let held = here_checked_out && file.checkout.as_ref().is_some_and(|c| c.user == me.user);

        let folder = self.settings.place_for(&file.folder);
        let wanted = folder.join(&file.name);
        let same = |path: &&PathBuf| {
            path.to_string_lossy().to_lowercase() == wanted.to_string_lossy().to_lowercase()
        };
        // Before anything reads it, because reading a listed file downloads it.
        if let Some(found) = here.iter().find(same).or(here.first()) {
            mend(found, versions)?;
        }
        let path = match (here.iter().find(same), here.first().cloned()) {
            (Some(path), _) => path.clone(),
            (None, None) => {
                self.make_folders(&folder)?;
                list(&folder, &file.name, &latest, held)?;
                wanted
            }
            // It was moved or renamed in the vault, or put here before it had a folder there.
            (None, Some(old)) => {
                if held || !protected(&old) || self.version_of(&old, file)?.is_none() {
                    old
                } else {
                    self.make_folders(&folder)?;
                    // Looked at now, because one may have appeared since the folder was read, and
                    // renaming would replace it.
                    ensure!(
                        !wanted.try_exists()?,
                        "there is another file at {}",
                        wanted.display()
                    );
                    working::rename(&old, &wanted)?;
                    wanted
                }
            }
        };

        // Another user's work in progress on this computer is read-only until they are back, and
        // theirs again then. Only the attribute changes, never the content.
        if here_checked_out && !is_online_only(&path) && protected(&path) == held {
            working::set_writable(&path, held)?;
        }

        // Again, in case it was renamed just now.
        mend(&path, &self.known[&file.uid].versions)?;
        let now = local(&path)?;
        if now.online_only {
            if now
                .identity
                .as_ref()
                .is_none_or(|i| i.version != latest.number)
            {
                // Refused by Windows if the file has changes, whatever was found above.
                open_details(&path, WRITE_DAC)?.update(
                    UpdateOptions::default()
                        .metadata(metadata(&latest, held))
                        .blob(&identity(&file.name, &latest)?)
                        .update_if_in_sync()
                        .dehydrate()
                        .mark_in_sync(),
                    None,
                )?;
            }
            if protected(&path) == held {
                working::set_writable(&path, held)?;
            }
        }
        let mut version = self.version_of(&path, file)?;
        if let Some(found) = &version
            && !here_checked_out
            && now.identity.is_none()
            && !now.online_only
            && protected(&path)
            // Shows it as up to date in Explorer, and lets its space be freed later.
            && !self.adopt(&path, &file.name, found)?
        {
            version = None;
        }
        match now.pin {
            PinState::Pinned if now.online_only => {
                open_details(&path, WRITE_DAC)?.hydrate(..)?;
            }
            PinState::Unpinned
                if !now.online_only
                    && !here_checked_out
                    && version.is_some()
                    && protected(&path) =>
            {
                let options = UpdateOptions::default().update_if_in_sync().dehydrate();
                open_details(&path, WRITE_DAC)?.update(options, None)?;
            }
            _ => {}
        }
        self.show(&path, status(file, held, version.map(|v| v.number)))
    }

    /// Which version a local file is. `None` means it has changes that aren't in the vault.
    fn version_of(&mut self, path: &Path, file: &FileInfo) -> Result<Option<Version>> {
        let versions = &self.known[&file.uid].versions;
        if let Some(identity) = local(path)?.identity {
            let known = versions.iter().find(|v| v.number == identity.version);
            if known.is_some_and(|v| v.checksum == identity.checksum) {
                return Ok(known.cloned());
            }
        }
        let about = fs::metadata(path)?;
        let (size, time) = (about.len(), about.modified()?);
        let checksum = match self.sums.get(path) {
            Some((s, t, checksum)) if (*s, *t) == (size, time) => *checksum,
            _ => {
                let checksum = working::checksum(path)?;
                self.sums.insert(path.to_owned(), (size, time, checksum));
                checksum
            }
        };
        Ok(versions.iter().find(|v| v.checksum == checksum).cloned())
    }

    /// Lets Windows keep track of a file that was put here by the helper or by hand. `false` means
    /// that it turned out to have changes that aren't in the vault.
    fn adopt(&mut self, path: &Path, name: &str, version: &Version) -> Result<bool> {
        let blob = identity(name, version)?;
        let seen = |about: fs::Metadata| Ok::<_, io::Error>((about.len(), about.modified()?));
        let before = seen(fs::metadata(path)?)?;
        // Read again, because the remembered checksum goes by size and time, which copying keeps,
        // and the mark set here lets the content be thrown away.
        if working::checksum(path)? != version.checksum {
            self.sums.remove(path);
            return Ok(false);
        }
        // Held only now, and briefly, so that nothing else is kept from the file while it is read.
        // One that is in use, or was just written, is tried again next time.
        let Ok(file) = hold(path) else {
            return Ok(true);
        };
        if seen(file.metadata()?)? != before {
            return Ok(true);
        }
        let mut details = Placeholder::from(file);
        if details.state()?.is_none() {
            let options = ConvertOptions::default().blob(blob).mark_in_sync();
            details.convert_to_placeholder(options, None)?;
        } else {
            details.update(UpdateOptions::default().blob(&blob).mark_in_sync(), None)?;
        }
        Ok(true)
    }

    fn make_folders(&self, folder: &Path) -> Result<()> {
        let mut path = self.settings.folder.clone();
        for part in folder.strip_prefix(&self.settings.folder)? {
            path.push(part);
            if !path.try_exists()? {
                fs::create_dir(&path)?;
                let options = ConvertOptions::default()
                    .blob(FOLDER_MARK.to_vec())
                    .mark_in_sync();
                open_details(&path, WRITE_DAC)?.convert_to_placeholder(options, None)?;
            }
        }
        Ok(())
    }

    /// Puts the icons and texts in Explorer's Status column.
    fn show(&mut self, path: &Path, status: Vec<ItemProperty>) -> Result<()> {
        // Windows only keeps these for files that it tracks.
        if self.shown.get(path) == Some(&status) || open_details(path, 0)?.state()?.is_none() {
            return Ok(());
        }
        // Windows refuses this for read-only files, so the protection is lifted for a moment.
        let protect = protected(path);
        if protect {
            working::set_writable(path, true)?;
        }
        let set = set_item_properties(path, &status);
        if protect {
            working::set_writable(path, false)?;
        }
        set?;
        self.shown.insert(path.to_owned(), status);
        Ok(())
    }
}

/// Takes away the notes of a time when the folder was not the vault folder.
fn remove_notices(root: &Path) -> Result<()> {
    let mut files = HashMap::new();
    let mut folders = Vec::new();
    walk(root, &mut files, &mut folders)?;
    for note in files
        .remove(&FORMER_NOTICE.to_lowercase())
        .into_iter()
        .flatten()
    {
        let _ = fs::remove_file(note);
    }
    Ok(())
}

fn is_ours(folder: &Path) -> bool {
    let info = open_details(folder, 0).map(|details| details.info());
    matches!(info, Ok(Ok(Some(info))) if info.blob() == FOLDER_MARK)
}

/// Takes unchanged copies off the disk, which leaves them listed. Says how many, and which could
/// not be. Never touched: what is writable (checked out, or the user's own), what differs from the
/// version it stands for, what a program has open, and the names in `keep` (lower case).
///
/// Each file is done on its own, held so that nothing can change it meanwhile, so that stopping
/// halfway leaves every file either as it was or listed.
pub fn clear_copies(root: &Path, keep: &HashSet<String>) -> Result<(usize, Vec<String>)> {
    let mut files = HashMap::new();
    let mut folders = Vec::new();
    if root.is_dir() {
        walk(root, &mut files, &mut folders)?;
    }
    let (mut cleared, mut left) = (0, Vec::new());
    for (name, paths) in files {
        if keep.contains(&name) {
            continue;
        }
        for path in paths {
            // SOLIDWORKS leaves this beside a file it has open.
            let mut lock = std::ffi::OsString::from("~$");
            lock.push(path.file_name().unwrap_or_default());
            if path.with_file_name(lock).exists() {
                continue;
            }
            match clear_one(&path) {
                Ok(true) => cleared += 1,
                Ok(false) => {}
                Err(e) => left.push(format!("{}: {e:#}", path.display())),
            }
        }
    }
    left.sort();
    Ok((cleared, left))
}

/// `false` means that it was to stay.
fn clear_one(path: &Path) -> Result<bool> {
    let now = local(path)?;
    let Some(identity) = now.identity else {
        return Ok(false);
    };
    if now.online_only || !protected(path) || now.pin == PinState::Pinned {
        return Ok(false);
    }
    if working::checksum(path)? != identity.checksum {
        return Ok(false);
    }
    let seen = |about: fs::Metadata| Ok::<_, io::Error>((about.len(), about.modified()?));
    let before = seen(fs::metadata(path)?)?;
    // Shared with nobody: this fails while any program has the file open. Let go at once, because
    // the program that serves the folder reads the file before Windows empties it.
    drop(
        OpenOptions::new()
            .access_mode(DELETE | WRITE_DAC)
            .share_mode(0)
            .custom_flags(OPEN_REPARSE_POINT)
            .open(path)?,
    );
    // Held so that nobody can write, rename or remove it meanwhile.
    let file = hold(path)?;
    if seen(file.metadata()?)? != before {
        return Ok(false);
    }
    let options = UpdateOptions::default().update_if_in_sync().dehydrate();
    Placeholder::from(file).update(options, None)?;
    Ok(true)
}

/// Collects files by lower-case name, and folders with the outer ones first.
fn walk(
    folder: &Path,
    files: &mut HashMap<String, Vec<PathBuf>>,
    folders: &mut Vec<PathBuf>,
) -> Result<()> {
    for entry in fs::read_dir(folder).with_context(|| format!("reading {}", folder.display()))? {
        let path = entry?.path();
        // Links could lead anywhere, so they are left alone.
        let about = fs::symlink_metadata(&path)?;
        if about.is_dir() {
            folders.push(path.clone());
            walk(&path, files, folders)?;
        } else if about.is_file()
            && let Some(name) = path.file_name()
        {
            let name = name.to_string_lossy().to_lowercase();
            files.entry(name).or_default().push(path);
        }
    }
    Ok(())
}

fn identity(name: &str, version: &Version) -> Result<Vec<u8>> {
    Ok(serde_json::to_vec(&Identity {
        name: name.to_owned(),
        version: version.number,
        checksum: version.checksum,
    })?)
}

fn metadata(version: &Version, writable: bool) -> Metadata {
    // Windows counts tenths of a microsecond from the year 1601.
    let at = version.at.parse::<jiff::Timestamp>().unwrap_or_default();
    let time = i64::try_from(at.as_nanosecond() / 100).unwrap_or(0) + 116_444_736_000_000_000;
    let metadata = Metadata::file()
        .size(version.size)
        .creation_time(time)
        .last_access_time(time)
        .last_write_time(time)
        .change_time(time);
    if writable {
        metadata
    } else {
        metadata.attributes(READ_ONLY)
    }
}

/// Adds a file to the folder without its content.
fn list(folder: &Path, name: &str, version: &Version, writable: bool) -> Result<()> {
    PlaceholderCreateInfo::new(name)
        .metadata(metadata(version, writable))
        .blob(identity(name, version)?)
        .mark_in_sync()
        .create(folder)?;
    Ok(())
}

fn status(file: &FileInfo, held: bool, local: Option<u32>) -> Vec<ItemProperty> {
    let item = |id, value: String, icon| ItemProperty {
        id,
        value,
        icon: format!("%SystemRoot%\\system32\\imageres.dll,{icon}"),
    };
    let (state, icon) = match file.state {
        State::InWork => ("In Work", 97),
        State::Released => ("Released", 101),
        State::MinorEdit => ("Minor Edit", 290),
        State::Obsolete => ("Obsolete", 207),
    };
    let state = match file.revision {
        Some(revision) => format!("{state}, revision {revision}"),
        None => state.to_owned(),
    };
    let mut all = vec![item(1, state, icon)];
    match &file.checkout {
        Some(_) if held => all.push(item(2, "Checked out here".into(), 247)),
        Some(c) => all.push(item(
            2,
            format!("Checked out by {} on {}", c.user, c.computer),
            54,
        )),
        None => {}
    }
    match local {
        None => all.push(item(3, "Has changes that aren't in the vault".into(), 278)),
        Some(number) if number != file.latest_version => all.push(item(
            3,
            format!(
                "Version {number}, and the latest is {}",
                file.latest_version
            ),
            79,
        )),
        Some(_) => {}
    }
    all
}

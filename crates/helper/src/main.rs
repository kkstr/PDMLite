//! Does the vault work for the SOLIDWORKS add-in, which runs it once for each action.
//!
//! The answer is one line of JSON: `{"ok": ...}` or `{"error": "..."}`. Text that isn't a plain
//! file name or number comes in on standard input, so it never has to be quoted.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use serde::Deserialize;
use serde_json::{Value, json};
use vault::{ActionKind, FileInfo, Job, JobState, Move, State, StateKind, Version};
use working::{Source, Standing};

use pdm_helper::api::{self, Refused};
use pdm_helper::client::{Client, TOO_OLD_TO_REPLACE, UploadHeader, unreachable, unsure};
use pdm_helper::settings::{self, Clearing, Settings};

#[derive(Parser)]
#[command(
    name = "pdm-helper",
    version,
    about = "Vault work for the SOLIDWORKS add-in"
)]
struct Cli {
    /// Settings file [default: PDMLite\helper.json in the user's application data]
    #[arg(long, env = "PDM_HELPER_SETTINGS", global = true)]
    settings: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Save the server, vault folder and a way in, given as JSON on standard input: a username and
    /// password, a key, or neither to keep the key in use
    Setup,
    /// Show the server and vault folder in use
    Settings,
    /// Say who is signed in on this computer, and with what rights
    Session,
    /// Sign in to the vault that is set up: {username, password, keep} as JSON on standard input
    SignIn,
    /// Sign out. {confirmed} on standard input: without it, nothing happens, and what is
    /// checked out here is listed, so that it can be asked first
    SignOut,
    /// Ask the server something for the administration window: {method, path, body} as JSON on
    /// standard input
    Api,
    /// Say how a local file stands against the vault
    Status { file: PathBuf },
    /// Say briefly how many local files stand. A JSON list of paths comes on standard input
    Overview,
    /// Show the data card, history and use of a file in the vault
    Details { name: String },
    /// Find files. The text comes on standard input
    Search,
    /// Reserve a file and make the local copy editable
    CheckOut {
        file: PathBuf,
        /// The file was added from there a moment ago, though its place is in the vault folder
        #[arg(long)]
        just_added: bool,
    },
    /// Store a local file, given as JSON on standard input. New files are added
    CheckIn,
    /// Let go of a file. The local copy keeps its content
    UndoCheckOut { file: PathBuf },
    /// Release, new-revision, minor-edit, finish-minor-edit, retire or reinstate
    ChangeState { file: PathBuf, action: String },
    /// Put the latest version of a file, and all it uses, in the vault folder
    Open { name: String },
    /// Show what renaming or moving a file involves
    Relocation { name: String },
    /// Get fresh copies of the files that use what will be renamed or moved, as JSON on standard
    /// input. SOLIDWORKS then changes the paths in them
    PrepareRelocation,
    /// Rename and move, with those changed copies, given as JSON on standard input
    Relocate,
    /// Like check-in, but replaces the latest version. "version" says which that is. A command of its
    /// own, because an older pdm-helper would not notice another field and add a version.
    Overwrite,
    /// Whether a check-in may replace the latest version. A list of paths on standard input.
    Overwritable,
    /// Change the state of files. {transition, files, values?, comment?, latest?} on standard input.
    Transition,
    /// Fresh copies of the files about to be released. {files} on standard input.
    PrepareRelease,
    /// Release with what was written into those copies. On standard input.
    ReleaseWithContent,
    /// The waiting jobs, each with the names of the files it needs.
    Jobs,
    /// Take a job and get its files. {id} on standard input.
    TakeJob,
    /// Keep a job that takes long. {id} on standard input.
    RenewJob,
    /// Put a job back that can't be started now, so that it was no attempt. {id} on standard
    /// input.
    GiveBackJob,
    /// Store what a job made. {id, name, path} on standard input.
    FinishJob,
    /// End a job as failed for good, so that only a person starts it again. {id, message} on
    /// standard input.
    StopJob,
    /// Say why a job made nothing. {id, skipped, message} on standard input.
    EndJob,
    /// What has been made from a file, newest first.
    Exports { name: String },
    /// Get an export. {file, id, to?} on standard input.
    SaveExport,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SetupRequest {
    server: String,
    #[serde(deserialize_with = "settings::tidy")]
    folder: PathBuf,
    #[serde(default)]
    key: String,
    #[serde(default)]
    username: String,
    #[serde(default)]
    password: String,
    /// Which computer to sign in as. Only needed to override the usual choice.
    computer: Option<String>,
    /// Says that the files in the folder belong to this vault, so that it is used as it is. A new
    /// server address then also leads to the same vault as before.
    #[serde(default)]
    same_vault: bool,
    /// Saves the server and folder without signing in, if there is no sign-in to keep.
    #[serde(default)]
    later: bool,
    /// Left out, it stays as it was.
    add_new_files: Option<bool>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SignInRequest {
    username: String,
    password: String,
    #[serde(default)]
    keep: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SignOutRequest {
    #[serde(default)]
    confirmed: bool,
    /// Changes the setting of the same name before signing out.
    clear_copies: Option<bool>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RelocateRequest {
    moves: Vec<Move>,
    /// Empty when only preparing.
    #[serde(default)]
    users: Vec<ChangedUser>,
}

/// A file that uses what is renamed or moved.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ChangedUser {
    name: String,
    version: u32,
    /// The changed copy.
    copy: PathBuf,
}

/// What the add-in read from the open file.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TransitionRequest {
    transition: i64,
    /// The local files to move.
    files: Vec<PathBuf>,
    #[serde(default)]
    values: BTreeMap<String, String>,
    #[serde(default)]
    comment: String,
    /// Set when what is on the screen is what gets approved or released, so it must be the
    /// latest.
    #[serde(default)]
    latest: bool,
}

#[derive(Deserialize)]
struct PrepareRequest {
    files: Vec<PathBuf>,
}

#[derive(Deserialize)]
struct WrittenRequest {
    transition: i64,
    files: Vec<PathBuf>,
    #[serde(default)]
    values: BTreeMap<String, String>,
    #[serde(default)]
    comment: String,
    updates: Vec<Written>,
}

/// A copy that something has been written into.
#[derive(Deserialize)]
struct Written {
    name: String,
    version: u32,
    copy: PathBuf,
    /// {variable: value}, as it was put into the file.
    #[serde(default)]
    written: BTreeMap<String, String>,
}

#[derive(Deserialize)]
struct JobRequest {
    id: i64,
}

#[derive(Deserialize)]
struct FinishRequest {
    id: i64,
    name: String,
    path: PathBuf,
}

#[derive(Deserialize)]
struct EndRequest {
    id: i64,
    /// Nothing to make from this file, as opposed to something going wrong.
    #[serde(default)]
    skipped: bool,
    message: String,
}

#[derive(Deserialize)]
struct StopRequest {
    id: i64,
    message: String,
}

#[derive(Deserialize)]
struct SaveRequest {
    file: String,
    id: i64,
    to: Option<PathBuf>,
}

#[derive(Deserialize)]
struct CheckInRequest {
    file: PathBuf,
    comment: String,
    card: BTreeMap<String, String>,
    references: Vec<LocalReference>,
    /// This is the second version of a file added from there a moment ago.
    #[serde(default)]
    just_added: bool,
    /// The version to replace. Only for "overwrite", which needs it.
    version: Option<u32>,
    /// {configuration: {variable: value}}, as SOLIDWORKS has them.
    configurations: Option<Value>,
    active_configuration: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LocalReference {
    file: PathBuf,
    quantity: u32,
    /// Which of its configurations is used.
    configuration: Option<String>,
}

fn main() -> ExitCode {
    let (answer, code) = match run(Cli::parse()) {
        Ok(answer) => (json!({ "ok": answer }), ExitCode::SUCCESS),
        Err(e) => {
            let mut answer = json!({ "error": format!("{e:#}") });
            if let Some(refused) = e.downcast_ref::<Refused>() {
                if let Some(status) = refused.status {
                    answer["status"] = json!(status);
                }
                if refused.signed_out {
                    answer["signed_out"] = json!(true);
                }
                if refused.older {
                    answer["older"] = json!(true);
                }
            }
            (answer, ExitCode::FAILURE)
        }
    };
    println!("{answer}");
    code
}

fn run(cli: Cli) -> Result<Value> {
    let path = Settings::path(cli.settings)?;
    if let Command::Setup = cli.command {
        return setup(&path);
    }

    if let Command::Session = cli.command {
        return Ok(api::session(Settings::load(&path).ok().as_ref()));
    }

    match cli.command {
        Command::SignIn => return sign_in(&path),
        Command::SignOut => return sign_out(&path),
        _ => {}
    }

    let settings = Settings::load(&path).map_err(|e| Refused {
        message: format!("{e:#}"),
        signed_out: true,
        ..Refused::default()
    })?;
    if settings.key.is_empty() && !matches!(cli.command, Command::Settings) {
        return Err(Refused {
            message: "you are signed out of the vault".into(),
            signed_out: true,
            ..Refused::default()
        }
        .into());
    }
    let client = Client::new(&settings.server, &settings.key);
    match cli.command {
        Command::Setup | Command::Session | Command::SignIn | Command::SignOut => {
            unreachable!("handled above")
        }
        Command::Api => {
            // In fixed words, because what the parser says can quote a password in the body.
            let request = serde_json::from_str(&input()?)
                .map_err(|_| anyhow::anyhow!("the request made no sense"))?;
            api::api(&client, &request)
        }
        // Never the key: nothing needs it back.
        Command::Settings => Ok(json!({
            "server": settings.server,
            "folder": settings.folder,
            "add_new_files": settings.add_new_files,
        })),
        Command::Status { file } => status(&client, &settings, &file),
        Command::Overview => overview(&client, &settings, &from_input::<Vec<PathBuf>>()?),
        Command::Details { name } => details(&client, &name),
        Command::Search => Ok(json!(client.search(&input()?)?)),
        Command::CheckOut { file, just_added } => {
            if !just_added {
                in_its_place(&client, &settings, &file)?;
            }
            check_out(&client, &file)
        }
        Command::CheckIn => {
            let request: CheckInRequest = from_input()?;
            // Better refused than taken for one that adds a version.
            if request.version.is_some() {
                bail!("a check-in adds a version; replacing one is asked for with \"overwrite\"");
            }
            check_in(&client, &settings, &request)
        }
        Command::Overwrite => overwrite(&client, &settings, &from_input()?),
        Command::Overwritable => overwritable(&client, &from_input::<Vec<PathBuf>>()?),
        Command::UndoCheckOut { file } => {
            in_its_place(&client, &settings, &file)?;
            undo_check_out(&client, &file)
        }
        Command::ChangeState { file, action } => {
            let known = [
                "release",
                "new-revision",
                "minor-edit",
                "finish-minor-edit",
                "retire",
                "reinstate",
            ];
            if !known.contains(&action.as_str()) {
                bail!("\"{action}\" is not something a file can go through");
            }
            in_its_place(&client, &settings, &file)?;
            // Otherwise the file on screen would not be what gets released.
            let name = file_name(&file)?;
            if action.contains("release") || action.starts_with("finish") {
                let latest = latest(&client, name)?;
                if working::checksum(&file)? != latest.checksum {
                    bail!("this copy of {name} is not the latest version in the vault");
                }
            }
            Ok(json!(client.act::<FileInfo>(name, &action)?))
        }
        Command::Transition => transition(&client, &settings, from_input()?),
        Command::PrepareRelease => prepare_release(&client, &settings, &from_input()?),
        Command::ReleaseWithContent => release_with_content(&client, &settings, from_input()?),
        Command::Jobs => jobs(&client),
        Command::TakeJob => take_job(&client, from_input::<JobRequest>()?.id),
        Command::RenewJob => Ok(json!(client.job(
            from_input::<JobRequest>()?.id,
            "renew",
            None
        )?)),
        Command::GiveBackJob => give_back_job(&client, from_input::<JobRequest>()?.id),
        Command::FinishJob => finish_job(&client, from_input()?),
        Command::EndJob => end_job(&client, from_input()?),
        Command::StopJob => stop_job(&client, from_input()?),
        Command::Exports { name } => Ok(json!(client.exports(&name)?)),
        Command::SaveExport => save_export(&client, from_input()?),
        Command::Open { name } => open(&client, &settings, &name),
        Command::Relocation { name } => relocation(&client, &settings, &name),
        Command::PrepareRelocation => prepare_relocation(&client, &settings, &from_input()?),
        Command::Relocate => relocate(&client, &settings, from_input()?),
    }
}

/// Saves nothing until the server has taken the username and password, or the key, so that a
/// typing mistake can't replace settings that work.
fn setup(path: &Path) -> Result<Value> {
    // Said in fixed words, because what the parser says can quote the password.
    let request: SetupRequest = serde_json::from_str(&input()?)
        .map_err(|_| anyhow::anyhow!("the request made no sense"))?;
    if !request.folder.is_absolute() {
        bail!("the vault folder must be a full path");
    }
    let server = |address: &str| address.trim_end_matches('/').to_owned();
    let current = Settings::load(path).ok();
    let clear_copies = current.as_ref().is_none_or(|old| old.clear_copies);
    let keep = current.as_ref().is_none_or(|old| old.keep);
    let add_new_files = request
        .add_new_files
        .unwrap_or_else(|| current.as_ref().is_none_or(|old| old.add_new_files));
    let moved = current
        .as_ref()
        .is_some_and(|old| server(&old.server) != server(&request.server));
    if moved && !request.same_vault {
        check_new_folder(current.as_ref(), &request.folder)?;
    }
    // A folder taken into use must not hold files that would be mistaken for the vault's.
    let look = !moved
        && !request.same_vault
        && current
            .as_ref()
            .is_none_or(|old| old.folder != request.folder);
    // The name stays with the computer. It only means anything to the same vault.
    let known_computer = current
        .as_ref()
        .filter(|_| !moved || request.same_vault)
        .and_then(|old| old.computer.clone());
    // The settings in use, if they are for the same server. Its key is never sent to another.
    let mut old = current.filter(|_| !moved);
    let settings = |key: String, computer: String| Settings {
        server: request.server.clone(),
        key,
        folder: request.folder.clone(),
        computer: Some(computer),
        keep,
        clear_copies,
        add_new_files,
    };
    let save = |new: &Settings| {
        fs::create_dir_all(&new.folder)
            .with_context(|| format!("creating {}", new.folder.display()))?;
        stop_clearing(path)?;
        new.save(path)
    };

    // The server and the folder alone, to sign in afterwards.
    let signed_in = old.as_ref().is_some_and(|old| !old.key.is_empty());
    if request.later && request.key.is_empty() && !signed_in {
        if look && !request.same_vault {
            check_new_folder(None, &request.folder)?;
        }
        let computer = known_computer
            .unwrap_or_else(|| gethostname::gethostname().to_string_lossy().into_owned());
        save(&settings(String::new(), computer))?;
        return Ok(json!({ "signed_out": true }));
    }

    if request.username.is_empty() && request.password.is_empty() {
        let key = if request.key.is_empty() {
            let old = old.context("type the username and password, or a key")?;
            old.key
        } else {
            request.key.clone()
        };
        let client = Client::new(&request.server, &key);
        let me = client.me()?;
        if look {
            check_belongs(&client, &me.computer, &request.folder)?;
        }
        save(&settings(key, me.computer.clone()))?;
        return Ok(json!(me));
    }
    if request.username.is_empty() || request.password.is_empty() {
        bail!("type both the username and the password");
    }

    // Settings from before names were kept: ask while the old key still works, and keep the
    // answer, because signing in may first need that key to be revoked.
    if let Some(old) = &mut old
        && old.computer.is_none()
        && let Ok(me) = Client::new(&old.server, &old.key).me()
    {
        old.computer = Some(me.computer);
        old.save(path)?;
    }
    // With the key in use if it still works, so that nothing is made before a refusal.
    let mut look = look;
    if look && let Some(old) = &old {
        let client = Client::new(&old.server, &old.key);
        if let Ok(me) = client.me() {
            check_belongs(&client, &me.computer, &request.folder)?;
            look = false;
        }
    }
    let computer = request
        .computer
        .clone()
        .or_else(|| old.and_then(|old| old.computer))
        .or(known_computer)
        .unwrap_or_else(|| gethostname::gethostname().to_string_lossy().into_owned());
    let signed = Client::new(&request.server, "").sign_in(
        &request.username,
        &request.password,
        &computer,
    )?;
    if look {
        let client = Client::new(&request.server, &signed.key);
        if let Err(e) = check_belongs(&client, &signed.computer, &request.folder) {
            // The key is not going to be kept.
            let _ = client.sign_out();
            return Err(e);
        }
    }
    let new = settings(signed.key, signed.computer.clone());
    save(&new)?;
    // Using the new key ends the one it replaces. If that doesn't get through now, the first
    // thing done with the vault does it.
    let _ = Client::new(&new.server, &new.key).me();
    Ok(json!({ "user": signed.user, "computer": signed.computer }))
}

/// Signs in to the vault that the settings name. The folder and server stay as they are.
fn sign_in(path: &Path) -> Result<Value> {
    // In fixed words, because what the parser says can quote the password.
    let request: SignInRequest = serde_json::from_str(&input()?)
        .map_err(|_| anyhow::anyhow!("the request made no sense"))?;
    let mut settings = Settings::load(path)?;
    if request.username.is_empty() || request.password.is_empty() {
        bail!("type both the username and the password");
    }
    let computer = settings
        .computer
        .clone()
        .unwrap_or_else(|| gethostname::gethostname().to_string_lossy().into_owned());
    let signed = Client::new(&settings.server, "").sign_in(
        &request.username,
        &request.password,
        &computer,
    )?;
    settings.key = signed.key;
    settings.computer = Some(signed.computer);
    settings.keep = request.keep;
    stop_clearing(path)?;
    settings.save(path)?;
    // Using the new key ends the one it replaces.
    let _ = Client::new(&settings.server, &settings.key).me();
    Ok(api::session(Some(&settings)))
}

/// Forgets the key. What the password then keeps from others: nothing new is downloaded, and
/// unchanged copies are taken off the disk again. Work in progress is never touched.
fn sign_out(path: &Path) -> Result<Value> {
    let request: SignOutRequest = from_input()?;
    let mut settings = Settings::load(path)?;
    if let Some(clear) = request.clear_copies {
        settings.clear_copies = clear;
        settings.save(path)?;
    }
    if settings.key.is_empty() {
        return Ok(json!({ "signed_out": true, "held": [], "clearing": false }));
    }
    let client = Client::new(&settings.server, &settings.key);
    // Which files are checked out here, and what they use: all of that stays on the computer.
    let needed = client.me().and_then(|me| needed_here(&client, &me));
    // Not tried a second time below, because each try can take a while.
    let answers = !needed.as_ref().is_err_and(unreachable);
    let (held, keep) = match needed {
        Ok(found) => (found.0, Some(found.1)),
        // Without the server there is no telling what may be cleared, so nothing is.
        Err(_) => (Vec::new(), None),
    };
    if !request.confirmed {
        return Ok(json!({ "signed_out": false, "held": held }));
    }
    // Windows lets only the program that serves the folder empty its files, so it is told which
    // ones to keep, and does the rest when it sees that nobody is signed in.
    let reachable = keep.is_some();
    // One from an earlier time would clear by what was true then.
    stop_clearing(path)?;
    let clearing = reachable && settings.clear_copies;
    if let Some(keep) = keep
        && clearing
    {
        let request = clear_request(path);
        let stored = stored(&client, &settings.folder, &keep);
        fs::write(&request, serde_json::to_vec(&Clearing { keep, stored })?)
            .with_context(|| format!("writing {}", request.display()))?;
    }
    // Signed out here also when the server can't be told.
    let told = answers && client.sign_out().is_ok();
    settings.key = String::new();
    settings.keep = true;
    settings.save(path)?;
    Ok(json!({
        "signed_out": true,
        "held": held,
        "clearing": clearing,
        "server_told": told,
        "cleared_nothing_because_unreachable": !reachable && settings.clear_copies,
    }))
}

fn clear_request(settings: &Path) -> PathBuf {
    settings.with_extension("clear")
}

/// Whatever is not cleared away yet is wanted again, or was asked for by what is no longer true.
fn stop_clearing(settings: &Path) -> Result<()> {
    let request = clear_request(settings);
    match fs::remove_file(&request) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => {
            Err(e).with_context(|| format!("removing {}", request.display()))
        }
        _ => Ok(()),
    }
}

/// What the vault holds now of the files whose copies might be cleared. A file that it can't answer
/// for is left out, and so is not cleared.
#[cfg(windows)]
fn stored(
    client: &Client,
    folder: &Path,
    keep: &HashSet<String>,
) -> HashMap<String, Vec<vault::Checksum>> {
    pdm_helper::explorer::clearable(folder, keep)
        .into_iter()
        .filter_map(|(here, name)| {
            let versions = client.history(&name).ok()?;
            Some((here, versions.iter().map(|v| v.checksum).collect()))
        })
        .collect()
}

/// Only Windows has a folder to clear.
#[cfg(not(windows))]
fn stored(_: &Client, _: &Path, _: &HashSet<String>) -> HashMap<String, Vec<vault::Checksum>> {
    HashMap::new()
}

/// The names of the files checked out to this user on this computer, and those together with all
/// they use, at any depth, in lower case.
fn needed_here(client: &Client, me: &vault::Actor) -> Result<(Vec<String>, HashSet<String>)> {
    let mut waiting = VecDeque::new();
    let mut held = Vec::new();
    for file in client.files()? {
        if file
            .checkout
            .as_ref()
            .is_some_and(|c| c.computer == me.computer && c.user == me.user)
        {
            held.push(file.name.clone());
            // Every version, because the local one need not be the latest.
            for version in client.history(&file.name)? {
                waiting.push_back((file.name.clone(), version.number));
            }
        }
    }
    let mut keep: HashSet<String> = held.iter().map(|name| name.to_lowercase()).collect();
    let mut seen = HashSet::new();
    while let Some((name, version)) = waiting.pop_front() {
        if !seen.insert((name.to_lowercase(), version)) {
            continue;
        }
        for used in client.references(&name, version)? {
            // Under the name it has now, and the one it was referred to by.
            keep.insert(used.name.to_lowercase());
            if let Some(file) = client.file(&used.name)? {
                keep.insert(file.name.to_lowercase());
                keep.extend(file.former_names.iter().map(|name| name.to_lowercase()));
            }
            waiting.push_back((used.name, used.version));
        }
    }
    Ok((held, keep))
}

/// The files of one vault must not be taken for another's. Listed files of the old vault would
/// stay behind and never open, and downloaded ones would look like changes to the new one's.
fn check_new_folder(old: Option<&Settings>, folder: &Path) -> Result<()> {
    let holds_something =
        |folder: &Path| fs::read_dir(folder).is_ok_and(|mut entries| entries.next().is_some());
    let inside_old = old.is_some_and(|old| {
        old.vault_folder(&folder.join("any")).is_some() && holds_something(&old.folder)
    });
    if holds_something(folder) || inside_old {
        bail!(
            "that is a new server address, and {} holds files that may belong to another vault. Pick a new, empty folder. If the address leads to the same vault as before, say that the folder holds its files",
            folder.display()
        );
    }
    Ok(())
}

/// Refuses a folder with files that the vault doesn't have at those places, or not with that
/// content, unless they are checked out to this computer. That lets a computer be connected again
/// to the folder it used, and nothing else by accident.
fn check_belongs(client: &Client, computer: &str, folder: &Path) -> Result<()> {
    if !folder.is_dir() {
        return Ok(());
    }
    let place = Settings {
        folder: folder.to_owned(),
        ..Settings::default()
    };
    let files: HashMap<String, FileInfo> = client
        .files()?
        .into_iter()
        .map(|file| (file.name.to_lowercase(), file))
        .collect();
    let mut strangers = Vec::new();
    let mut folders = vec![folder.to_owned()];
    // A few are enough to say no, and this may be all of someone's documents.
    while let Some(next) = folders.pop()
        && strangers.len() < 5
    {
        for entry in fs::read_dir(&next).with_context(|| format!("reading {}", next.display()))? {
            let entry = entry?;
            let (path, kind) = (entry.path(), entry.file_type()?);
            let name = entry.file_name().to_string_lossy().to_lowercase();
            if kind.is_dir() {
                folders.push(path);
            // SOLIDWORKS and Windows leave these about.
            } else if !name.starts_with("~$")
                && !["desktop.ini", "thumbs.db"].contains(&name.as_str())
                // PDMLite's own, from when the folder was retired.
                && name != "this folder is not the vault any more.txt"
                && strangers.len() < 5
                && !belongs(client, computer, &place, files.get(&name), &path)?
            {
                strangers.push(path.strip_prefix(folder)?.display().to_string());
            }
        }
    }
    if !strangers.is_empty() {
        bail!(
            "{} holds files that the vault doesn't have like that: {}. Pick an empty folder, or move those out first. If the folder does belong to this vault, say so to use it as it is",
            folder.display(),
            strangers.join(", ")
        );
    }
    Ok(())
}

fn belongs(
    client: &Client,
    computer: &str,
    place: &Settings,
    file: Option<&FileInfo>,
    path: &Path,
) -> Result<bool> {
    let Some(file) = file else {
        return Ok(false);
    };
    let folder = place.vault_folder(path).unwrap_or_default();
    if folder.to_lowercase() != file.folder.to_lowercase() {
        return Ok(false);
    }
    if file
        .checkout
        .as_ref()
        .is_some_and(|c| c.computer == computer)
    {
        return Ok(true);
    }
    // Reading a file that is only listed would try to download it, so its size has to do.
    #[cfg(windows)]
    if pdm_helper::explorer::is_online_only(path) {
        let size = fs::metadata(path)?.len();
        let versions = client.history(&file.name)?;
        return Ok(versions
            .iter()
            .any(|v| v.size == size || v.overwritten.iter().any(|o| o.size == size)));
    }
    Ok(working::standing(client, &file.name, path)? != Standing::Changed)
}

fn input() -> Result<String> {
    let mut text = String::new();
    io::stdin().read_to_string(&mut text)?;
    // Windows programs may put a byte order mark in front of anything they pipe.
    Ok(text.trim_start_matches('\u{feff}').to_owned())
}

fn from_input<T: serde::de::DeserializeOwned>() -> Result<T> {
    serde_json::from_str(&input()?).context("the request made no sense")
}

fn file_name(path: &Path) -> Result<&str> {
    path.file_name()
        .and_then(|name| name.to_str())
        .with_context(|| format!("{} is not a usable file name", path.display()))
}

fn folder_of(path: &Path) -> &Path {
    path.parent().unwrap_or(Path::new("."))
}

fn latest(client: &Client, name: &str) -> Result<Version> {
    let newest = client.history(name)?.into_iter().next();
    newest.with_context(|| format!("{name} has no versions"))
}

/// A check-out belongs to the user and the computer: another user signed in here can't take over.
fn mine(file: &FileInfo, me: &vault::Actor) -> bool {
    file.checkout
        .as_ref()
        .is_some_and(|c| c.computer == me.computer && c.user == me.user)
}

fn held_here(client: &Client, file: &FileInfo) -> Result<bool> {
    Ok(match &file.checkout {
        Some(_) => mine(file, &client.me()?),
        None => false,
    })
}

fn status(client: &Client, settings: &Settings, path: &Path) -> Result<Value> {
    let name = file_name(path)?;
    let Some(file) = client.file(name)? else {
        return Ok(json!({ "in_vault": false, "working_revision": 0 }));
    };
    let held_here = held_here(client, &file)?;
    let (local, replaced) = numbered(working::standing(client, name, path)?, held_here);
    // The revision the content on screen belongs to, or will get when it is released.
    let working_revision = match (file.state_kind, file.next_revision, file.revision) {
        (StateKind::Released | StateKind::Obsolete, _, revision) => revision.unwrap_or(0),
        (_, Some(next), _) => next,
        // From a server that doesn't say, which has the first four states only.
        (_, None, Some(revision)) if file.state == State::InWork => revision + 1,
        (_, None, revision) => revision.unwrap_or(0),
    };
    Ok(json!({
        "in_vault": true,
        "held_here": held_here,
        // Which version the local file is. Null means it has changes that aren't in the vault.
        "local_version": local,
        // Whether that version holds something else now, so that the local file is an old copy.
        "replaced": replaced,
        "working_revision": working_revision,
        "card": client.card(name, file.latest_version)?,
        // Where the vault's copy belongs, if that is not this one.
        "expected": elsewhere(settings, &file, path),
        "file": file,
    }))
}

/// A path as Windows knows it, so that short names, links and capitals don't make one file look
/// like two. Whatever of it doesn't exist is taken as written.
fn real(path: &Path) -> PathBuf {
    if let Ok(found) = fs::canonicalize(path) {
        return found;
    }
    match (path.parent(), path.file_name()) {
        (Some(parent), Some(name)) => real(parent).join(name),
        _ => path.to_owned(),
    }
}

/// Where this computer's copy of a vault file belongs, if `path` is some other file.
fn elsewhere(settings: &Settings, file: &FileInfo, path: &Path) -> Option<PathBuf> {
    let expected = local_path(settings, file);
    let text = |path: &Path| real(path).to_string_lossy().to_lowercase();
    (!file.deleted && text(&expected) != text(path)).then_some(expected)
}

/// Another file that only has the same name must not be taken for the vault's.
fn in_its_place(client: &Client, settings: &Settings, path: &Path) -> Result<()> {
    let name = file_name(path)?;
    // Under a name it had before, the server says what it is called now.
    if let Some(file) = client.file(name)?
        && file.name.to_lowercase() == name.to_lowercase()
        && let Some(expected) = elsewhere(settings, &file, path)
    {
        bail!(
            "{} is not the vault's copy of {name}, which belongs at {}. Nothing was done. If this one holds your work, move it there first",
            path.display(),
            expected.display()
        );
    }
    Ok(())
}

/// One row for each path, in the same order.
fn overview(client: &Client, settings: &Settings, paths: &[PathBuf]) -> Result<Value> {
    let me = client.me()?;
    // An older server's files look the same, so the add-in has to be told which it is dealing with.
    let workflow = api::knows_users(&client.request("GET", "/me", None)?.1);
    // One request for all, because an assembly can use hundreds of files.
    let files: HashMap<String, FileInfo> = client
        .files()?
        .into_iter()
        .flat_map(|file| {
            let mut names = file.former_names.clone();
            names.push(file.name.clone());
            names
                .into_iter()
                .map(move |name| (name.to_lowercase(), file.clone()))
        })
        .collect();
    // The same for every file in one state, so asked once for each.
    let mut ways = HashMap::<String, Option<Value>>::new();
    let mut rows = Vec::new();
    for path in paths {
        let missing = !path.try_exists().unwrap_or(false);
        let Some(file) = files.get(&file_name(path)?.to_lowercase()) else {
            rows.push(json!({ "in_vault": false, "missing": missing }));
            continue;
        };
        let (local, replaced) = if missing {
            (None, false)
        } else {
            numbered(local_copy(client, file, path)?, mine(file, &me))
        };
        let transitions = if !workflow || file.checkout.is_some() || file.deleted {
            None
        } else if let Some(known) = ways.get(&file.state_key) {
            known.clone()
        } else {
            let asked = client.transitions(&file.name)?;
            ways.insert(file.state_key.clone(), asked.clone());
            asked
        };
        rows.push(json!({
            "transitions": transitions,
            "workflow": workflow,
            "in_vault": true,
            "missing": missing,
            "held_here": mine(file, &me),
            "local_version": local,
            "replaced": replaced,
            "expected": elsewhere(settings, file, path),
            "file": file,
        }));
    }
    Ok(json!(rows))
}

/// Which version a local file is, and whether that version holds something else now. No version
/// means that it has changes that aren't in the vault. That is also said of a file that is checked
/// out here and holds what was replaced, because the vault couldn't give that back.
fn numbered(copy: Standing, held_here: bool) -> (Option<u32>, bool) {
    match copy {
        Standing::Version(number) => (Some(number), false),
        Standing::Replaced(number) if !held_here => (Some(number), true),
        Standing::Replaced(_) | Standing::Changed => (None, false),
    }
}

fn local_copy(client: &Client, file: &FileInfo, path: &Path) -> Result<Standing> {
    // Known without reading the file, which would also download one that is only listed.
    #[cfg(windows)]
    if let Some((number, checksum)) = pdm_helper::explorer::tracked(path) {
        // The usual case, for which hundreds of files need no request each. A server that doesn't
        // say what the latest version holds can't replace versions either.
        if file
            .latest_checksum
            .is_none_or(|latest| (number, checksum) == (file.latest_version, latest))
        {
            return Ok(Standing::Version(number));
        }
        let copy = Standing::of(&checksum, &client.history(&file.name)?);
        if copy != Standing::Changed {
            return Ok(copy);
        }
    }
    working::standing(client, &file.name, path)
}

/// Whether a local file holds what the latest version holds now.
fn is_latest(client: &Client, file: &FileInfo, path: &Path) -> Result<bool> {
    Ok(local_copy(client, file, path)? == Standing::Version(file.latest_version))
}

fn details(client: &Client, name: &str) -> Result<Value> {
    let file = client
        .file(name)?
        .with_context(|| format!("{name} is not in the vault"))?;
    Ok(json!({
        "card": client.card(name, file.latest_version)?,
        "versions": client.history(name)?,
        "where_used": client.where_used(name, file.latest_version)?,
        "exports": client.exports(name)?,
    }))
}

fn check_out(client: &Client, path: &Path) -> Result<Value> {
    let name = file_name(path)?;
    // Checked first, so that a refusal doesn't leave the file checked out.
    working::check_replaceable(client, name, path)?;
    change_check_out(client, name, "check-out")?;
    let placed = latest(client, name).and_then(|version| {
        working::place(client, name, &version, folder_of(path), true)?;
        Ok(version)
    });
    let version = match placed {
        Ok(version) => version,
        Err(e) => {
            change_check_out(client, name, "undo-check-out")
                .with_context(|| format!("after: {e:#}"))?;
            return Err(e);
        }
    };
    Ok(json!({ "version": version.number }))
}

fn undo_check_out(client: &Client, path: &Path) -> Result<Value> {
    let name = file_name(path)?;
    // Without a local copy there are no changes to keep. Found out first, so that nothing has to
    // be asked of the server once the check-out is gone.
    let exists = path.try_exists()?;
    let has_changes = exists && working::matching_version(client, name, path)?.is_none();
    change_check_out(client, name, "undo-check-out")?;
    if exists && !has_changes {
        working::set_writable(path, false)
            .with_context(|| format!("{name} is no longer checked out"))?;
    }
    Ok(json!({ "has_changes": has_changes }))
}

/// Checks a file out, or lets go of it. If the server's answer is lost, asks how the file stands,
/// so that the user isn't left guessing.
fn change_check_out(client: &Client, name: &str, action: &str) -> Result<()> {
    let Err(e) = client.act::<serde::de::IgnoredAny>(name, action) else {
        return Ok(());
    };
    if !unsure(&e) {
        return Err(e);
    }
    let found = client.file(name).and_then(|file| {
        let file = file.with_context(|| format!("{name} is not in the vault"))?;
        held_here(client, &file)
    });
    match found {
        Ok(held) if held == (action == "check-out") => Ok(()),
        Ok(true) => Err(e.context(format!("{name} is still checked out to you"))),
        Ok(false) => Err(e.context(format!("{name} is not checked out to you"))),
        Err(_) => Err(e.context(format!("whether {name} is checked out to you isn't known"))),
    }
}

/// For each path, the latest version of that file and why a check-in can't replace it, if it can't.
/// A file that isn't in the vault has neither.
fn overwritable(client: &Client, paths: &[PathBuf]) -> Result<Value> {
    let mut rows = Vec::new();
    for path in paths {
        let name = file_name(path)?;
        rows.push(match client.file(name)? {
            None => json!({ "version": null, "reason": null }),
            Some(file) => match client.overwritable(&file.name)? {
                None => json!({ "version": file.latest_version, "reason": TOO_OLD_TO_REPLACE }),
                Some(it) => json!({ "version": it.version, "reason": it.reason }),
            },
        });
    }
    Ok(json!(rows))
}

/// A check-in that replaces the latest version instead of adding one.
fn overwrite(client: &Client, settings: &Settings, request: &CheckInRequest) -> Result<Value> {
    let name = file_name(&request.file)?;
    let version = request.version.context("say which version to replace")?;
    if client.file(name)?.is_none() {
        bail!("{name} is not in the vault, so there is no version of it to replace");
    }
    // Asked first, because an older server would hang up on the upload without a word.
    let answer = client.overwritable(name)?.context(TOO_OLD_TO_REPLACE)?;
    if let Some(reason) = answer.reason {
        bail!(
            "version {} of {name} can't be replaced, because {reason}. Check it in as a new version",
            answer.version
        );
    }
    store(client, settings, request, Some(version))
}

fn check_in(client: &Client, settings: &Settings, request: &CheckInRequest) -> Result<Value> {
    store(client, settings, request, None)
}

/// Stores a file as the next version, or in place of one that is given.
fn store(
    client: &Client,
    settings: &Settings,
    request: &CheckInRequest,
    replaces: Option<u32>,
) -> Result<Value> {
    let name = file_name(&request.file)?;
    let is_new = client.file(name)?.is_none();
    // A new file may come from anywhere.
    if !is_new && !request.just_added {
        in_its_place(client, settings, &request.file)?;
    }
    let action = match replaces {
        Some(_) => "overwrite",
        None if is_new => "add",
        None => "check-in",
    };

    let mut references = Vec::new();
    let mut problems = Vec::new();
    for used in &request.references {
        let used_name = file_name(&used.file)?;
        // The version that is really used is the one on disk, which need not be the latest.
        let stored = client.file(used_name)?;
        let in_vault = stored.is_some();
        let other = stored
            .filter(|file| file.name.to_lowercase() == used_name.to_lowercase())
            .and_then(|file| elsewhere(settings, &file, &used.file));
        if !in_vault {
            problems.push(format!("{used_name} is not in the vault"));
        } else if !used.file.try_exists()? {
            problems.push(format!("{} is missing", used.file.display()));
        } else {
            let version = match working::standing(client, used_name, &used.file)? {
                Standing::Version(number) => number,
                // Checking it in, or getting the latest version, would do nothing for this one.
                _ if other.is_some() => {
                    problems.push(format!(
                        "{} is not the vault's copy of {used_name}, which belongs at {}. Use that one, or give this one another name",
                        used.file.display(),
                        other.unwrap_or_default().display()
                    ));
                    continue;
                }
                Standing::Replaced(number) => {
                    problems.push(format!(
                        "{used_name} is an old copy: version {number} was replaced since. Get the latest version"
                    ));
                    continue;
                }
                Standing::Changed => {
                    problems.push(format!("{used_name} has changes that are not checked in"));
                    continue;
                }
            };
            let mut reference = json!({
                "name": used_name,
                "version": version,
                "quantity": used.quantity,
            });
            if let Some(configuration) = &used.configuration {
                reference["configuration"] = json!(configuration);
            }
            references.push(reference);
        }
    }
    if !problems.is_empty() {
        bail!("check these in first:\n{}", problems.join("\n"));
    }

    // Taken before the upload, so a file that is saved again halfway through is refused.
    let checksum = working::checksum(&request.file)?;
    let header = UploadHeader {
        checksum: checksum.to_string(),
        comment: &request.comment,
        references,
        card: &request.card,
        configurations: request.configurations.as_ref(),
        active_configuration: request.active_configuration.as_deref(),
        version: replaces,
    };
    let version = client.upload(name, action, &header, &request.file)?;
    // Stored safely by now, so trouble with anything else is not a failure.
    let mut warnings = Vec::new();
    match working::protect_stored(&request.file, &checksum) {
        Ok(true) => {}
        Ok(false) => warnings.push(format!(
            "{name} was saved again while it was being stored, and the vault doesn't have those changes. To keep them, move this copy somewhere else, check the file out and put them in"
        )),
        Err(e) => warnings.push(format!("{e:#}")),
    }
    if let Some(folder) = settings.vault_folder(&request.file)
        && is_new
        && !folder.is_empty()
        && let Err(e) = client.move_to(name, &folder)
    {
        warnings.push(format!("{e:#}"));
    }
    // Also not a failure if the server has gone quiet since.
    let part_number = match client.file(name) {
        Ok(file) => file.and_then(|file| file.part_number),
        Err(e) => {
            // One that comes of the same trouble needs no words of its own.
            if warnings.is_empty() {
                warnings.push(format!("{e:#}"));
            }
            None
        }
    };
    Ok(json!({
        "version": version.number,
        "part_number": part_number,
        "warning": (!warnings.is_empty()).then(|| warnings.join("\n")),
    }))
}

fn transition(client: &Client, settings: &Settings, request: TransitionRequest) -> Result<Value> {
    let mut names = Vec::new();
    for path in &request.files {
        let name = file_name(path)?;
        in_its_place(client, settings, path)?;
        // One that isn't on this computer can't differ from what is looked at.
        if request.latest
            && path.try_exists()?
            && let file = client
                .file(name)?
                .with_context(|| format!("{name} is not in the vault"))?
            && !is_latest(client, &file, path)?
        {
            bail!("this copy of {name} is not the latest version in the vault");
        }
        names.push(name.to_owned());
    }
    let moved = client.transition(&json!({
        "transition": request.transition,
        "files": names,
        "values": request.values,
        "comment": request.comment,
    }))?;
    Ok(json!(moved))
}

/// Fresh copies of the latest versions, to write the approval into. Never the local files, which
/// may differ. Each has a folder of its own, so that SOLIDWORKS takes none of them for another's
/// part.
fn prepare_release(
    client: &Client,
    settings: &Settings,
    request: &PrepareRequest,
) -> Result<Value> {
    let staging = tempfile::Builder::new()
        .prefix("pdmlite-release-")
        .tempdir()?;
    let mut files = Vec::new();
    for (place, path) in request.files.iter().enumerate() {
        let name = file_name(path)?;
        in_its_place(client, settings, path)?;
        let file = client
            .file(name)?
            .with_context(|| format!("{name} is not in the vault"))?;
        let version = latest(client, name)?;
        // What is looked at is what gets approved.
        if path.try_exists()? && !is_latest(client, &file, path)? {
            bail!("this copy of {name} is not the latest version in the vault");
        }
        let folder = staging.path().join(place.to_string());
        let copy = working::place(client, name, &version, &folder, true)?;
        note_source(&copy, &version)?;
        files.push(json!({
            "name": name,
            "version": version.number,
            "copy": copy,
            "path": path,
            "folder": file.folder,
            "revision": file.revision,
            "next_revision": file.next_revision,
            "fields": client.card(name, version.number)?.fields,
        }));
    }
    // The add-in removes it once it is done with it.
    Ok(json!({ "staging": staging.keep(), "files": files }))
}

/// The note beside a copy that SOLIDWORKS is to change, with the checksum of what it was made from.
/// The answer and the request that come in between are the add-in's, which needn't know of it.
fn source_note(copy: &Path) -> PathBuf {
    let mut name = copy.as_os_str().to_owned();
    name.push(".made-from");
    name.into()
}

fn note_source(copy: &Path, version: &Version) -> Result<()> {
    let note = source_note(copy);
    fs::write(&note, version.checksum.to_string())
        .with_context(|| format!("writing {}", note.display()))
}

/// Has the server refuse the change if that content was replaced since. Its version keeps its number, so
/// the number alone doesn't tell.
fn add_source(update: &mut Value, copy: &Path) -> Result<()> {
    let note = source_note(copy);
    match fs::read_to_string(&note) {
        Ok(checksum) => update["made_from"] = json!(checksum),
        // Not a copy that was prepared here, such as one from before this was noted.
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e).with_context(|| format!("reading {}", note.display())),
    }
    Ok(())
}

fn release_with_content(
    client: &Client,
    settings: &Settings,
    request: WrittenRequest,
) -> Result<Value> {
    let mut names = Vec::new();
    for path in &request.files {
        names.push(file_name(path)?.to_owned());
    }
    let mut updates = Vec::new();
    for update in &request.updates {
        let content = fs::File::open(&update.copy)
            .with_context(|| format!("opening {}", update.copy.display()))?;
        let (checksum, size) = vault::Checksum::of(content)?;
        let mut row = json!({
            "name": update.name,
            "version": update.version,
            "checksum": checksum,
            "size": size,
            "written": update.written,
        });
        add_source(&mut row, &update.copy)?;
        updates.push(row);
    }
    let change = json!({
        "transition": request.transition,
        "files": names,
        "values": request.values,
        "comment": request.comment,
        "updates": updates,
    });
    let copies: Vec<PathBuf> = request.updates.into_iter().map(|u| u.copy).collect();
    client.transition_with_content(&change, &copies)?;

    // The vault is right by now, so trouble with local copies is not a failure.
    let mut problems = Vec::new();
    for name in &names {
        if let Err(e) = refresh(client, settings, name) {
            problems.push(format!("{name}: {e:#}"));
        }
    }
    Ok(json!({ "problems": problems }))
}

/// The names a job needs: its file and everything that version uses, at the versions it used
/// them. A name used at two versions comes once, as the nearer of the two.
fn job_files(client: &Client, job: &Job) -> Result<Vec<(String, u32)>> {
    let mut wanted = vec![(job.file.clone(), job.version)];
    let mut seen = HashSet::from([job.file.to_lowercase()]);
    let mut next = 0;
    while next < wanted.len() {
        let (name, version) = wanted[next].clone();
        next += 1;
        // It is joined to a folder, so the server is not taken at its word.
        vault::check_name(&name)?;
        for used in client.references(&name, version)? {
            if seen.insert(used.name.to_lowercase()) {
                wanted.push((used.name, used.version));
            }
        }
    }
    Ok(wanted)
}

/// The jobs that are waiting, oldest first, each with the names it needs, so that one whose names
/// are open in SOLIDWORKS can be left for later.
fn jobs(client: &Client) -> Result<Value> {
    let mut waiting = Vec::new();
    for job in client.jobs()? {
        if job.state != JobState::Waiting {
            continue;
        }
        let names: Vec<String> = job_files(client, &job)?.into_iter().map(|f| f.0).collect();
        let mut row = json!(job);
        row["names"] = json!(names);
        waiting.push(row);
    }
    Ok(json!(waiting))
}

/// Takes a job, and puts what it works on into a folder of its own, read-only.
fn take_job(client: &Client, id: i64) -> Result<Value> {
    let job = client.job(id, "take", None)?;
    let prepared = prepare_job(client, &job);
    if let Err(e) = &prepared {
        // So that it doesn't stay taken for as long as the lease lasts.
        let _ = client.job(id, "failed", Some(&format!("{e:#}")));
    }
    prepared
}

fn prepare_job(client: &Client, job: &Job) -> Result<Value> {
    let staging = tempfile::Builder::new().prefix("pdmlite-job-").tempdir()?;
    for (name, number) in job_files(client, job)? {
        let version = version_of(client, &name, number)?;
        working::place(client, &name, &version, staging.path(), false)?;
    }
    let mut answer = json!({
        "job": job,
        "file": staging.path().join(&job.file),
        "part_number": client.card(&job.file, job.version)?.part_number,
    });
    let options = &job.action.options;
    if job.action.kind == ActionKind::Macro {
        let name = options
            .get("file")
            .and_then(Value::as_str)
            .context("the action names no macro")?;
        vault::check_name(name)?;
        let number = options
            .get("version")
            .and_then(Value::as_u64)
            .context("the action names no version")?;
        let version = version_of(client, name, u32::try_from(number)?)?;
        // Only the very file that the administrator named is run.
        if options.get("checksum").and_then(Value::as_str)
            != Some(version.checksum.to_string().as_str())
        {
            bail!("{name} is not the macro that the action was set up with");
        }
        // In a folder of its own, so that it can't be taken for something the job made.
        let folder = staging.path().join("macro");
        answer["macro"] = json!(working::place(client, name, &version, &folder, false)?);
    }
    // The add-in removes it once it is done with it.
    answer["folder"] = json!(staging.keep());
    Ok(answer)
}

fn version_of(client: &Client, name: &str, number: u32) -> Result<Version> {
    client
        .history(name)?
        .into_iter()
        .find(|version| version.number == number)
        .with_context(|| format!("{name} has no version {number}"))
}

/// `given_back` is false from a server that can't take a job back, which the add-in then holds on
/// to. `not_held` says that it isn't this computer's any more, so there is nothing to hold.
fn give_back_job(client: &Client, id: i64) -> Result<Value> {
    let (status, reply) = client.request("POST", &format!("/jobs/{id}/give-back"), None)?;
    match status {
        200 => Ok(json!({ "given_back": true, "not_held": false })),
        404 | 405 => Ok(json!({ "given_back": false, "not_held": false })),
        409 => Ok(json!({ "given_back": false, "not_held": true })),
        _ => bail!(
            "{}",
            reply["error"].as_str().map_or_else(
                || format!("the server answered with status {status}"),
                Into::into
            )
        ),
    }
}

fn finish_job(client: &Client, request: FinishRequest) -> Result<Value> {
    Ok(json!(client.finish_job(
        request.id,
        &request.name,
        &request.path
    )?))
}

fn end_job(client: &Client, request: EndRequest) -> Result<Value> {
    let what = if request.skipped { "skipped" } else { "failed" };
    Ok(json!(client.job(
        request.id,
        what,
        Some(&request.message)
    )?))
}

/// For a job that must not be tried again by itself. The server gives a failed job another go, so
/// it is failed until it says so no more, without fetching or running anything. One that another
/// computer is doing by now is left to it.
fn stop_job(client: &Client, request: StopRequest) -> Result<Value> {
    let me = client.me()?;
    loop {
        let Some(job) = client.jobs()?.into_iter().find(|job| job.id == request.id) else {
            return Ok(json!({ "stopped": false }));
        };
        match job.state {
            JobState::Waiting => {
                client.job(job.id, "take", None)?;
            }
            JobState::Running if job.computer.as_deref() == Some(me.computer.as_str()) => {}
            state => return Ok(json!({ "stopped": state == JobState::Failed })),
        }
        client.job(job.id, "failed", Some(&request.message))?;
    }
}

/// Writes an export where the user wants it, or under its own name in a new folder in Temp.
fn save_export(client: &Client, request: SaveRequest) -> Result<Value> {
    let exports = client.exports(&request.file)?;
    let export = exports
        .iter()
        .find(|export| export.id == request.id)
        .context("there is no such export")?;
    let to = match request.to {
        Some(to) => to,
        None => {
            vault::check_name(&export.name)?;
            tempfile::Builder::new()
                .prefix("pdmlite-export-")
                .tempdir()?
                .keep()
                .join(&export.name)
        }
    };
    let folder = to.parent().context("no folder to save it in")?;
    let mut temp = tempfile::NamedTempFile::new_in(folder)?;
    client.download_export(export.id, &mut temp)?;
    if working::checksum(temp.path())? != export.checksum {
        bail!(
            "{} arrived damaged. Nothing was written, so try again",
            export.name
        );
    }
    temp.persist(&to)
        .with_context(|| format!("writing {}", to.display()))?;
    Ok(json!({ "path": to }))
}

/// Gets the latest version of everything, not the versions once recorded, because this is for
/// carrying on with work. Local files that are checked out here are left alone.
fn open(client: &Client, settings: &Settings, name: &str) -> Result<Value> {
    let me = client.me()?;
    let mut waiting = VecDeque::from([name.to_owned()]);
    let mut seen = HashSet::new();
    let mut wanted = Vec::new();
    while let Some(name) = waiting.pop_front() {
        if !seen.insert(name.to_lowercase()) {
            continue;
        }
        let file = client
            .file(&name)?
            .with_context(|| format!("{name} is not in the vault"))?;
        let used = client.references(&file.name, file.latest_version)?;
        waiting.extend(used.into_iter().map(|used| used.name));
        let folder = settings.place_for(&file.folder);
        let path = folder.join(&file.name);
        // Whoever holds it on this computer, the copy with their work stays.
        let held = file
            .checkout
            .as_ref()
            .is_some_and(|c| c.computer == me.computer);
        if !(held && path.try_exists()?) {
            let version = latest(client, &file.name)?;
            wanted.push((file.name.clone(), version, folder, mine(&file, &me)));
        }
    }
    // All checked before any is written, so a refusal doesn't leave a mixture of versions.
    for (name, _, folder, _) in &wanted {
        working::check_replaceable(client, name, &folder.join(name))?;
    }
    // Parts first: once the assembly is there, so is everything it needs.
    for (name, version, folder, held) in wanted.iter().rev() {
        working::place(client, name, version, folder, *held)?;
    }
    let top = client
        .file(name)?
        .context("the file vanished from the vault")?;
    Ok(json!({ "path": settings.place_for(&top.folder).join(top.name), "fetched": wanted.len() }))
}

fn local_path(settings: &Settings, file: &FileInfo) -> PathBuf {
    settings.place_for(&file.folder).join(&file.name)
}

fn relocation(client: &Client, settings: &Settings, name: &str) -> Result<Value> {
    let files = client.files()?;
    let named = |name: &str| {
        let mut files = files.iter();
        files.find(|file| file.name.to_lowercase() == name.to_lowercase())
    };
    let file = named(name).with_context(|| format!("{name} is not in the vault"))?;
    let mut folders: Vec<&str> = files.iter().map(|file| file.folder.as_str()).collect();
    folders.sort_unstable();
    folders.dedup();
    // A drawing usually has the name of what it draws, so it may want to come along.
    let stem = file.name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    let drawing = named(&format!("{stem}.SLDDRW")).filter(|drawing| drawing.uid != file.uid);
    let me = client.me()?.computer;
    let held: Vec<PathBuf> = files
        .iter()
        .filter(|file| file.checkout.as_ref().is_some_and(|c| c.computer == me))
        .map(|file| local_path(settings, file))
        .filter(|path| path.exists())
        .collect();
    let drawing_users = match drawing {
        Some(drawing) => client.used_by(&drawing.name)?,
        None => Vec::new(),
    };
    Ok(json!({
        "file": file,
        "path": local_path(settings, file),
        "folders": folders,
        "users": client.used_by(&file.name)?,
        "drawing": drawing,
        "drawing_users": drawing_users,
        // Being worked on here, so they may use the file without the vault knowing it yet.
        "held": held,
    }))
}

/// What a move changes, and everything that uses the files whose name or folder changes.
fn affected(client: &Client, moves: &[Move]) -> Result<(Vec<FileInfo>, Vec<FileInfo>)> {
    let mut moved = Vec::new();
    let mut users: Vec<FileInfo> = Vec::new();
    for step in moves {
        let file = client
            .file(&step.name)?
            .with_context(|| format!("{} is not in the vault", step.name))?;
        let same = |a: &str, b: &str| a.to_lowercase() == b.to_lowercase();
        // To Windows, a change between upper and lower case is no change.
        if !same(&file.name, &step.new_name) || !same(&file.folder, &step.folder) {
            for user in client.used_by(&file.name)? {
                if !users.iter().any(|known| known.uid == user.uid) {
                    users.push(user);
                }
            }
        }
        moved.push(file);
    }
    Ok((moved, users))
}

fn prepare_relocation(
    client: &Client,
    settings: &Settings,
    request: &RelocateRequest,
) -> Result<Value> {
    let (moved, users) = affected(client, &request.moves)?;
    let mut problems = Vec::new();
    let mut named = HashSet::new();
    for file in moved.iter().chain(&users) {
        if !named.insert(&file.uid) {
            continue;
        }
        let path = local_path(settings, file);
        if let Some(held) = &file.checkout {
            problems.push(format!(
                "{} is checked out by {} on {}",
                file.name, held.user, held.computer
            ));
        } else if path.try_exists()? && local_copy(client, file, &path)? == Standing::Changed {
            problems.push(format!(
                "{} has changes that are not in the vault",
                file.name
            ));
        }
    }
    if !problems.is_empty() {
        bail!("sort these out first:\n{}", problems.join("\n"));
    }

    let staging = tempfile::Builder::new()
        .prefix("pdmlite-rename-")
        .tempdir()?;
    let mut copies = Vec::new();
    for user in &users {
        let version = latest(client, &user.name)?;
        let copy = working::place(client, &user.name, &version, staging.path(), true)?;
        note_source(&copy, &version)?;
        copies.push(json!({
            "name": user.name,
            "version": version.number,
            "copy": copy,
            "path": local_path(settings, user),
        }));
    }
    let moves: Vec<_> = request
        .moves
        .iter()
        .zip(&moved)
        .map(|(step, file)| {
            let to = settings.place_for(&step.folder).join(&step.new_name);
            json!({ "from": local_path(settings, file), "to": to })
        })
        .collect();
    // The add-in removes it once it is done with it.
    Ok(json!({ "staging": staging.keep(), "moves": moves, "users": copies }))
}

fn relocate(client: &Client, settings: &Settings, request: RelocateRequest) -> Result<Value> {
    let mut before = Vec::new();
    for step in &request.moves {
        let file = client.file(&step.name)?;
        before.push(file.with_context(|| format!("{} is not in the vault", step.name))?);
    }
    let mut updates = Vec::new();
    for user in &request.users {
        let content = fs::File::open(&user.copy)
            .with_context(|| format!("opening {}", user.copy.display()))?;
        let (checksum, size) = vault::Checksum::of(content)?;
        let mut update = json!({
            "name": user.name,
            "version": user.version,
            "checksum": checksum,
            "size": size,
        });
        add_source(&mut update, &user.copy)?;
        updates.push(update);
    }
    let names: Vec<String> = request.users.iter().map(|user| user.name.clone()).collect();
    let change = json!({ "moves": request.moves, "updates": updates });
    let copies: Vec<PathBuf> = request.users.into_iter().map(|user| user.copy).collect();
    let after = client.relocate(&change, &copies)?;

    // The vault is right by now, so trouble with local copies is not a failure.
    let mut problems = Vec::new();
    for (old, new) in before.iter().zip(&after) {
        let (from, to) = (local_path(settings, old), local_path(settings, new));
        if let Err(e) = move_local(&from, &to) {
            problems.push(format!("{}: {e:#}", from.display()));
        }
    }
    for name in &names {
        // The name may be an old one by now, which still leads to the file.
        if let Err(e) = refresh(client, settings, name) {
            problems.push(format!("{name}: {e:#}"));
        }
    }
    Ok(json!({ "path": local_path(settings, &after[0]), "problems": problems }))
}

fn move_local(from: &Path, to: &Path) -> Result<()> {
    if from == to || !from.try_exists()? {
        return Ok(());
    }
    let same = from.to_string_lossy().to_lowercase() == to.to_string_lossy().to_lowercase();
    if to.try_exists()? && !same {
        bail!("there already is a file at {}", to.display());
    }
    fs::create_dir_all(folder_of(to))?;
    match working::rename(from, to) {
        // The program behind the File Explorer folder may have been quicker.
        Err(_) if !same && to.try_exists()? && !from.try_exists()? => Ok(()),
        other => other,
    }
}

/// Replaces a local copy, if there is one, by the latest version.
fn refresh(client: &Client, settings: &Settings, name: &str) -> Result<()> {
    let file = client
        .file(name)?
        .with_context(|| format!("{name} is not in the vault"))?;
    let path = local_path(settings, &file);
    #[cfg(windows)]
    if pdm_helper::explorer::is_online_only(&path) {
        return Ok(());
    }
    if !file.deleted && path.try_exists()? {
        let version = latest(client, &file.name)?;
        working::place(client, &file.name, &version, folder_of(&path), false)?;
    }
    Ok(())
}

//! Does the vault work for the SOLIDWORKS add-in, which runs it once for each action.
//!
//! The answer is one line of JSON: `{"ok": ...}` or `{"error": "..."}`. Text that isn't a plain
//! file name or number comes in on standard input, so it never has to be quoted.

mod client;

use std::collections::{BTreeMap, HashSet, VecDeque};
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, Result, anyhow, bail};
use clap::{Parser, Subcommand};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use vault::{FileInfo, State, UsedVersion, Version};
use working::Source;

use client::{Client, UploadHeader};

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
    /// Save the server, key and working folder, given as JSON on standard input
    Setup,
    /// Show the server and working folder in use
    Settings,
    /// Say how a local file stands against the vault
    Status { file: PathBuf },
    /// Find files. The text comes on standard input
    Search,
    /// Reserve a file and make the local copy editable
    CheckOut { file: PathBuf },
    /// Store a local file, given as JSON on standard input. New files are added
    CheckIn,
    /// Let go of a file. The local copy keeps its content
    UndoCheckOut { file: PathBuf },
    /// Release, new-revision, minor-edit, finish-minor-edit, retire or reinstate
    ChangeState { file: PathBuf, action: String },
    /// Put the latest version of a file, and all it uses, in the working folder
    Open { name: String },
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Settings {
    server: String,
    key: String,
    folder: PathBuf,
}

/// What the add-in read from the open file.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CheckInRequest {
    file: PathBuf,
    comment: String,
    card: BTreeMap<String, String>,
    references: Vec<LocalReference>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LocalReference {
    file: PathBuf,
    quantity: u32,
}

fn main() -> ExitCode {
    let (answer, code) = match run(Cli::parse()) {
        Ok(answer) => (json!({ "ok": answer }), ExitCode::SUCCESS),
        Err(e) => (json!({ "error": format!("{e:#}") }), ExitCode::FAILURE),
    };
    println!("{answer}");
    code
}

fn run(cli: Cli) -> Result<Value> {
    let path = settings_path(cli.settings)?;
    if let Command::Setup = cli.command {
        let settings: Settings = from_input()?;
        if !settings.folder.is_absolute() {
            bail!("the working folder must be a full path");
        }
        // Checked before saving, so that a typing mistake can't replace settings that work.
        let me = Client::new(&settings.server, &settings.key).me()?;
        fs::create_dir_all(&settings.folder)
            .with_context(|| format!("creating {}", settings.folder.display()))?;
        save_settings(&path, &settings)?;
        return Ok(json!(me));
    }

    let text = fs::read_to_string(&path).map_err(|_| {
        anyhow!("this computer isn't connected to a vault yet; open the settings first")
    })?;
    let settings: Settings =
        serde_json::from_str(&text).with_context(|| format!("reading {}", path.display()))?;
    let client = Client::new(&settings.server, &settings.key);
    match cli.command {
        Command::Setup => unreachable!("handled above"),
        // Never the key: nothing needs it back.
        Command::Settings => Ok(json!({ "server": settings.server, "folder": settings.folder })),
        Command::Status { file } => status(&client, &file),
        Command::Search => Ok(json!(client.search(&input()?)?)),
        Command::CheckOut { file } => check_out(&client, &file),
        Command::CheckIn => check_in(&client, &from_input()?),
        Command::UndoCheckOut { file } => undo_check_out(&client, &file),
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
        Command::Open { name } => open(&client, &name, &settings.folder),
    }
}

fn settings_path(given: Option<PathBuf>) -> Result<PathBuf> {
    if let Some(path) = given {
        return Ok(path);
    }
    let folder = std::env::var_os("APPDATA").context("there is no application data folder")?;
    Ok(Path::new(&folder).join("PDMLite").join("helper.json"))
}

fn save_settings(path: &Path, settings: &Settings) -> Result<()> {
    let folder = path.parent().context("the settings file needs a folder")?;
    let partial = path.with_extension("new");
    fs::create_dir_all(folder)
        .and_then(|()| fs::write(&partial, serde_json::to_vec_pretty(settings)?))
        .and_then(|()| fs::rename(&partial, path))
        .with_context(|| format!("saving {}", path.display()))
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

fn held_here(client: &Client, file: &FileInfo) -> Result<bool> {
    Ok(match &file.checkout {
        Some(checkout) => checkout.computer == client.me()?.computer,
        None => false,
    })
}

fn status(client: &Client, path: &Path) -> Result<Value> {
    let name = file_name(path)?;
    let Some(file) = client.file(name)? else {
        return Ok(json!({ "in_vault": false, "working_revision": 0 }));
    };
    let local = working::matching_version(client, name, path)?.map(|version| version.number);
    // The revision the content on screen belongs to, or will get when it is released.
    let working_revision = match (file.state, file.revision) {
        (State::InWork, Some(revision)) => revision + 1,
        (_, revision) => revision.unwrap_or(0),
    };
    Ok(json!({
        "in_vault": true,
        "held_here": held_here(client, &file)?,
        // Which version the local file is. Null means it has changes that aren't in the vault.
        "local_version": local,
        "working_revision": working_revision,
        "card": client.card(name, file.latest_version)?,
        "file": file,
    }))
}

fn check_out(client: &Client, path: &Path) -> Result<Value> {
    let name = file_name(path)?;
    // Checked first, so that a refusal doesn't leave the file checked out.
    working::check_replaceable(client, name, path)?;
    let version: Version = client.act(name, "check-out")?;
    if let Err(e) = working::place(client, name, &version, folder_of(path), true) {
        client
            .act::<Value>(name, "undo-check-out")
            .with_context(|| format!("{name} is still checked out, after: {e:#}"))?;
        return Err(e);
    }
    Ok(json!({ "version": version.number }))
}

fn undo_check_out(client: &Client, path: &Path) -> Result<Value> {
    let name = file_name(path)?;
    client.act::<Value>(name, "undo-check-out")?;
    let unchanged = path.try_exists()? && working::matching_version(client, name, path)?.is_some();
    if unchanged {
        working::set_writable(path, false)?;
    }
    Ok(json!({ "has_changes": !unchanged }))
}

fn check_in(client: &Client, request: &CheckInRequest) -> Result<Value> {
    let name = file_name(&request.file)?;
    let action = match client.file(name)? {
        None => "add",
        Some(_) => "check-in",
    };

    let mut references = Vec::new();
    let mut problems = Vec::new();
    for used in &request.references {
        let used_name = file_name(&used.file)?;
        // The version that is really used is the one on disk, which need not be the latest.
        if client.file(used_name)?.is_none() {
            problems.push(format!("{used_name} is not in the vault"));
        } else if !used.file.try_exists()? {
            problems.push(format!("{} is missing", used.file.display()));
        } else if let Some(version) = working::matching_version(client, used_name, &used.file)? {
            references.push(UsedVersion {
                name: used_name.to_owned(),
                version: version.number,
                quantity: used.quantity,
            });
        } else {
            problems.push(format!("{used_name} has changes that are not checked in"));
        }
    }
    if !problems.is_empty() {
        bail!("check these in first:\n{}", problems.join("\n"));
    }

    let header = UploadHeader {
        // Taken before the upload, so a file that is saved again halfway through is refused.
        checksum: working::checksum(&request.file)?.to_string(),
        comment: &request.comment,
        references,
        card: &request.card,
    };
    let version = client.upload(name, action, &header, &request.file)?;
    // Stored safely by now, so trouble with the local copy is not a failure.
    let warning = working::set_writable(&request.file, false).err();
    let file = client
        .file(name)?
        .context("the file vanished from the vault")?;
    Ok(json!({
        "version": version.number,
        "part_number": file.part_number,
        "warning": warning.map(|e| format!("{e:#}")),
    }))
}

/// Gets the latest version of everything, not the versions once recorded, because this is for
/// carrying on with work. Local files that are checked out here are left alone.
fn open(client: &Client, name: &str, folder: &Path) -> Result<Value> {
    let me = client.me()?.computer;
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
        let path = folder.join(&file.name);
        let held = file.checkout.as_ref().is_some_and(|c| c.computer == me);
        if !(held && path.try_exists()?) {
            let version = latest(client, &file.name)?;
            wanted.push((file.name.clone(), version, held));
        }
    }
    // All checked before any is written, so a refusal doesn't leave a mixture of versions.
    for (name, _, _) in &wanted {
        working::check_replaceable(client, name, &folder.join(name))?;
    }
    // Parts first: once the assembly is there, so is everything it needs.
    for (name, version, held) in wanted.iter().rev() {
        working::place(client, name, version, folder, *held)?;
    }
    let top = client
        .file(name)?
        .context("the file vanished from the vault")?;
    Ok(json!({ "path": folder.join(top.name), "fetched": wanted.len() }))
}

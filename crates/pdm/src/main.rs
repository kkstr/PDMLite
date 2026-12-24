//! Command line for the vault. It works on the vault folder directly; `pdm-server` is what serves
//! the vault to other computers.

mod rotate;

use std::env;
use std::fs::File;
use std::io::{self, IsTerminal};
use std::path::{Path, PathBuf};
use std::process::{self, ExitCode};

use anyhow::{Context, Result, bail};
use clap::{Args, Parser, Subcommand};
use jiff::Timestamp;
use vault::{
    Action, Actor, Card, CheckIn, FileInfo, Health, Move, Reference, Relocation, Said, UsedVersion,
    Variable, VariableType, Vault, Version, Which,
};

#[derive(Parser)]
#[command(
    name = "pdm",
    version,
    about = "PDMLite: a personal vault for CAD files"
)]
struct Cli {
    /// The vault folder
    #[arg(long, env = "PDM_VAULT", global = true)]
    vault: Option<PathBuf>,
    /// Who to record in the history [default: the signed-in user]
    #[arg(long, env = "PDM_USER", global = true)]
    user: Option<String>,
    /// Which computer holds check-outs [default: this computer's name]
    #[arg(long, env = "PDM_COMPUTER", global = true)]
    computer: Option<String>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Make a new, empty vault
    Init,
    /// Add a new file to the vault as version 1
    Add {
        file: PathBuf,
        #[command(flatten)]
        details: Details,
    },
    /// Reserve a file for this computer and get an editable copy
    Checkout {
        name: String,
        /// Working folder to put it in
        #[arg(long, default_value = ".")]
        to: PathBuf,
    },
    /// Store an edited file as the next version and let go of it
    Checkin {
        file: PathBuf,
        /// Replace the latest version instead of adding one. Refused if anything rests on it, such
        /// as a release or an assembly that uses it
        #[arg(long)]
        replace: bool,
        #[command(flatten)]
        details: Details,
    },
    /// Let go of a file without storing a new version (the local copy is left alone)
    UndoCheckout {
        name: String,
        /// Also release a file held by another computer, whose edits can then not be checked in
        #[arg(long)]
        force: bool,
    },
    /// Get a read-only copy of a version
    Get {
        name: String,
        /// Version number [default: the latest]
        #[arg(long)]
        version: Option<u32>,
        /// Also get everything it was built from, in the exact versions recorded
        #[arg(long)]
        with_references: bool,
        /// Working folder to put it in
        #[arg(long, default_value = ".")]
        to: PathBuf,
    },
    /// Release a file as the next revision
    Release { name: String },
    /// Start work on the next revision of a released file
    NewRevision { name: String },
    /// Open a released file for a small fix on the same revision
    MinorEdit { name: String },
    /// Release a small fix on the same revision
    FinishMinorEdit {
        name: String,
        #[command(flatten)]
        checked: Signed,
    },
    /// Say that a file in work has been checked
    Check {
        name: String,
        #[command(flatten)]
        checked: Signed,
    },
    /// Approve a checked file, ready to release
    Approve {
        name: String,
        #[command(flatten)]
        approved: Signed,
    },
    /// Send a checked or approved file back to work
    SendBack {
        name: String,
        /// Why
        #[arg(long, short = 'm')]
        comment: String,
    },
    /// Take a step of the workflow by its name, such as "Start Work". For steps that ask nothing
    Step {
        name: String,
        step: String,
        /// Why
        #[arg(long, short = 'm')]
        comment: Option<String>,
    },
    /// Make a released file obsolete
    Retire { name: String },
    /// Bring an obsolete file back to Released
    Reinstate { name: String },
    /// Show the data card
    Card {
        name: String,
        /// Version number [default: the latest]
        #[arg(long)]
        version: Option<u32>,
    },
    /// Show every release of a file
    Revisions { name: String },
    /// Move a file that nothing uses to another folder, such as Projects/Bracket. Use "" for the
    /// top level. Move other files from SOLIDWORKS or File Explorer, which update what uses them
    Move { name: String, folder: String },
    /// Rename a file that nothing uses. Its old name stays reserved
    Rename { name: String, new_name: String },
    /// Hide a file from the vault. Nothing is lost, and `recover` brings it back
    Delete { name: String },
    /// Bring back a deleted file with its whole history
    Recover { name: String },
    /// List the files in the vault
    List {
        /// List the deleted files instead
        #[arg(long)]
        deleted: bool,
    },
    /// Show every version of a file
    History { name: String },
    /// Show what a version was built from
    Uses {
        name: String,
        #[arg(long)]
        version: Option<u32>,
    },
    /// Show which assemblies and drawings were built from a version
    WhereUsed {
        name: String,
        #[arg(long)]
        version: Option<u32>,
    },
    /// Show the change log
    Log,
    /// Set a user's password for signing in to pdm-server, adding an administrator of that name
    /// if there is no such user. Whoever signed in as them before has to do it again. Asks
    /// twice, or reads one line if the password is piped in
    PasswordSet {
        username: String,
        /// Make the user, as an administrator. Without this an unknown name is refused, unless
        /// there is no user yet
        #[arg(long)]
        new_administrator: bool,
    },
    /// For when nobody can get in: enable a user and make them an administrator. Set a password
    /// with password-set if it is forgotten too
    AdminRestore { username: String },
    /// List the users, and which of them are administrators or disabled
    UserList,
    /// What administrators have changed, newest first
    AdminLog {
        /// How many entries to show
        #[arg(long, default_value_t = 50)]
        limit: u32,
    },
    /// Make a key that lets a computer use the vault through pdm-server
    KeyAdd {
        /// The computer's name, which will hold its check-outs
        name: String,
        /// Only let it read
        #[arg(long)]
        read_only: bool,
    },
    /// List the computers that have a key
    KeyList,
    /// Stop a computer's key from working
    KeyRevoke { name: String },
    /// Re-read every stored file and report any damage
    Verify,
    /// Make a complete, checked copy of the vault in a new folder
    Backup { to: PathBuf },
    /// Mark a folder or drive as the place for regular backups
    BackupPrepare { folder: PathBuf },
    /// Make a dated backup in a prepared folder, then remove the oldest ones
    BackupRotate {
        folder: PathBuf,
        /// How many backups to keep
        #[arg(long, default_value_t = 14, value_parser = clap::value_parser!(u16).range(1..))]
        keep: u16,
    },
    /// Run a command and record how it went, so that the web page can warn about failures
    RunJob {
        /// backup, verify or cloud
        #[arg(value_parser = ["backup", "verify", "cloud"])]
        name: String,
        #[arg(last = true, required = true)]
        command: Vec<String>,
    },
    /// Turn a backup into a new vault folder (set by --vault)
    Restore { backup: PathBuf },
}

/// What goes with checking or approving.
#[derive(Args)]
struct Signed {
    /// Your initials, 1 to 5 letters
    #[arg(long)]
    initials: String,
    /// The day, as YYYY-MM-DD [default: today]
    #[arg(long)]
    date: Option<String>,
}

#[derive(Args)]
struct Details {
    /// What changed
    #[arg(long, short = 'm', default_value = "")]
    comment: String,
    /// A file this one uses, as NAME, NAME:VERSION, NAME*QUANTITY or NAME:VERSION*QUANTITY.
    /// Without a version, the copy beside the file decides; with no copy there, the latest is used.
    #[arg(long, value_name = "REFERENCE", value_parser = parse_reference)]
    uses: Vec<Reference>,
    /// State that this version uses no other files
    #[arg(long, conflicts_with = "uses")]
    uses_nothing: bool,
    /// Fill in a data card field, as "FIELD=VALUE". Leave the value out to clear it. Fields that
    /// aren't mentioned keep their value
    #[arg(long = "set", value_name = "FIELD=VALUE", value_parser = parse_field)]
    fields: Vec<(String, String)>,
}

fn parse_field(text: &str) -> Result<(String, String), String> {
    let (field, value) = text.split_once('=').ok_or("write it as FIELD=VALUE")?;
    Ok((field.trim().to_owned(), value.trim().to_owned()))
}

/// `:` and `*` can't appear in Windows file names, so they are safe as separators.
fn parse_reference(text: &str) -> Result<Reference, String> {
    let number = |text: &str| {
        text.parse::<u32>()
            .ok()
            .filter(|&n| n > 0)
            .ok_or_else(|| format!("\"{text}\" is not a whole number above 0"))
    };
    let (rest, quantity) = match text.rsplit_once('*') {
        Some((rest, quantity)) => (rest, number(quantity)?),
        None => (text, 1),
    };
    let (name, version) = match rest.rsplit_once(':') {
        Some((name, version)) => (name, Some(number(version)?)),
        None => (rest, None),
    };
    Ok(Reference {
        name: name.to_owned(),
        version,
        quantity,
        configuration: None,
    })
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("error: {e:#}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> Result<ExitCode> {
    let root = cli
        .vault
        .context("say which vault to use with --vault or the PDM_VAULT variable")?;
    match &cli.command {
        Command::Init => {
            Vault::create(&root)?;
            println!("Created an empty vault in {}", root.display());
            return Ok(ExitCode::SUCCESS);
        }
        Command::Restore { backup } => {
            let health = Vault::restore(backup, &root)?;
            println!(
                "Restored to {}. All {} stored files were checked",
                root.display(),
                health.files_checked
            );
            return Ok(left_out(&health));
        }
        Command::BackupPrepare { folder } => {
            rotate::prepare(folder)?;
            println!("{} is ready for backups", folder.display());
            return Ok(ExitCode::SUCCESS);
        }
        Command::RunJob { name, command } => return run_job(&root, name, command),
        _ => {}
    }

    let vault = Vault::open(&root)?;
    let actor = || actor(cli.user.clone(), cli.computer.clone());
    match cli.command {
        Command::BackupRotate { folder, keep } => {
            let made = rotate::run(&vault, &folder, keep.into(), Timestamp::now())?;
            println!("Backed up to {}", made.display());
        }
        Command::Init
        | Command::Restore { .. }
        | Command::BackupPrepare { .. }
        | Command::RunJob { .. } => unreachable!("handled above"),
        Command::Add { file, details } => {
            let details = check_in_details(&vault, &file, details)?;
            let version = vault.add(&actor()?, file_name(&file)?, open(&file)?, &details)?;
            finish_check_in(&file, &version)?;
        }
        Command::Checkin {
            file,
            replace,
            details,
        } => {
            let details = check_in_details(&vault, &file, details)?;
            let (actor, name) = (actor()?, file_name(&file)?);
            let version = if replace {
                let latest = vault.file(name)?.latest_version;
                vault.overwrite(&actor, name, latest, open(&file)?, &details)?
            } else {
                vault.check_in(&actor, name, open(&file)?, &details)?
            };
            finish_check_in(&file, &version)?;
        }
        Command::Checkout { name, to } => {
            let actor = actor()?;
            let name = vault.file(&name)?.name;
            // Checked first, so that a refusal doesn't leave the file checked out.
            working::check_replaceable(&vault, &name, &to.join(&name))?;
            let version = vault.check_out(&actor, &name)?;
            match working::place(&vault, &name, &version, &to, true) {
                Ok(path) => println!(
                    "Checked out version {} to {}",
                    version.number,
                    path.display()
                ),
                Err(e) => {
                    vault
                        .undo_check_out(&actor, &name, false)
                        .with_context(|| format!("{name} is still checked out, after: {e:#}"))?;
                    return Err(e);
                }
            }
        }
        Command::UndoCheckout { name, force } => {
            vault.undo_check_out(&actor()?, &name, force)?;
            println!("{name} is no longer checked out. Any local copy was left as it is");
        }
        Command::Get {
            name,
            version,
            with_references,
            to,
        } => {
            let computer = actor()?.computer;
            let mut wanted = if with_references {
                vault.with_references(&name, version)?
            } else {
                vec![(vault.file(&name)?.name, vault.version(&name, version)?)]
            };
            // All checked before any is written, so a refusal doesn't leave a mixture of versions.
            for (name, _) in &wanted {
                working::check_replaceable(&vault, name, &to.join(name))?;
            }
            // The assembly itself goes last: once it is there, so is everything it needs.
            wanted.reverse();
            for (name, version) in &wanted {
                let held = vault.file(name)?.checkout;
                let held_here = held.is_some_and(|c| c.computer == computer);
                let path = working::place(&vault, name, version, &to, held_here)?;
                println!("Got version {} as {}", version.number, path.display());
            }
        }
        Command::Release { name } => change_state(&vault, &actor()?, &name, Action::Release)?,
        Command::NewRevision { name } => {
            change_state(&vault, &actor()?, &name, Action::NewRevision)?;
        }
        Command::MinorEdit { name } => {
            change_state(&vault, &actor()?, &name, Action::MinorEdit)?;
        }
        Command::FinishMinorEdit { name, checked } => {
            sign(&vault, &actor()?, &name, "finish-minor-edit", checked)?;
        }
        Command::Check { name, checked } => {
            sign(&vault, &actor()?, &name, "check", checked)?;
        }
        Command::Approve { name, approved } => {
            sign(&vault, &actor()?, &name, "approve", approved)?;
        }
        Command::SendBack { name, comment } => {
            let approved = vault.file(&name)?.state_key == "approved";
            let key = if approved {
                "approve-back"
            } else {
                "check-back"
            };
            let said = Said {
                comment: Some(comment),
                ..Said::default()
            };
            told(&vault.transition(&actor()?, &name, Which::Key(key), &said)?);
        }
        Command::Step {
            name,
            step,
            comment,
        } => {
            let workflow = vault.workflow()?;
            let key = vault.file(&name)?.state_key;
            let state = workflow.states.iter().find(|s| s.key == key);
            let state = state.context("the vault has no such state")?.id;
            let steps = workflow.transitions.iter();
            let from_here = steps.filter(|t| t.from == state && !t.retired);
            let Some(found) = from_here
                .clone()
                .find(|t| t.name.eq_ignore_ascii_case(&step))
            else {
                let names: Vec<_> = from_here.map(|t| t.name.as_str()).collect();
                bail!(
                    "{name} has no step called {step}. It has: {}",
                    names.join(", ")
                );
            };
            let said = Said {
                comment,
                ..Said::default()
            };
            told(&vault.transition(&actor()?, &name, Which::Id(found.id), &said)?);
        }
        Command::Retire { name } => change_state(&vault, &actor()?, &name, Action::Retire)?,
        Command::Reinstate { name } => {
            change_state(&vault, &actor()?, &name, Action::Reinstate)?;
        }
        Command::Card { name, version } => {
            print_card(&vault.card(&name, version)?, &vault.variables()?);
        }
        Command::Revisions { name } => {
            for r in vault.revisions(&name)? {
                println!(
                    "rev {}  v{}  {}  checked by {} on {}",
                    r.revision, r.version, r.at, r.user, r.computer
                );
            }
        }
        Command::Move { name, folder } => {
            let folder = vault.move_to(&actor()?, &name, &folder)?;
            println!("{name} is now in /{folder}");
        }
        Command::Rename { name, new_name } => {
            let file = vault.file(&name)?;
            let change = Relocation {
                moves: vec![Move {
                    name,
                    new_name,
                    folder: file.folder,
                }],
                updates: Vec::new(),
            };
            vault.relocate(&actor()?, &change, io::empty())?;
            println!("{} is now called {}", file.name, change.moves[0].new_name);
        }
        Command::Delete { name } => {
            vault.delete(&actor()?, &name)?;
            println!("Deleted {name}. Use \"pdm recover\" to bring it back");
        }
        Command::Recover { name } => {
            vault.recover(&actor()?, &name)?;
            println!("Recovered {name}");
        }
        Command::List { deleted } => {
            let files = if deleted {
                vault.deleted_files()?
            } else {
                vault.files()?
            };
            for file in files {
                let held = file.checkout.map_or(String::new(), |c| {
                    format!("  checked out by {} on {}", c.user, c.computer)
                });
                let state = match file.revision {
                    None => format!("  {}", file.state_name),
                    Some(revision) => format!("  {} rev {revision}", file.state_name),
                };
                let folder = if file.folder.is_empty() {
                    String::new()
                } else {
                    format!("{}/", file.folder)
                };
                println!(
                    "{folder}{}  v{}{state}{held}",
                    file.name, file.latest_version
                );
            }
        }
        Command::History { name } => {
            for v in vault.history(&name)? {
                println!(
                    "v{}  {}  {} on {}  {} bytes  {}",
                    v.number, v.at, v.user, v.computer, v.size, v.comment
                );
                for o in &v.overwritten {
                    println!(
                        "    replaced {}  {} on {}  {} bytes  {}",
                        o.at, o.user, o.computer, o.size, o.comment
                    );
                }
            }
        }
        Command::Uses { name, version } => {
            print_used(vault.references(&name, version)?);
            if vault.card(&name, version)?.unread {
                println!("{UNREAD}");
            }
        }
        Command::WhereUsed { name, version } => print_used(vault.where_used(&name, version)?),
        Command::Log => {
            for entry in vault.log(0)? {
                let version = entry.version.map_or(String::new(), |v| format!(" v{v}"));
                let was = entry.was.map_or(String::new(), |was| match &*entry.action {
                    "move" => format!("  was in /{was}"),
                    _ => format!("  was {was}"),
                });
                let said = entry
                    .comment
                    .map_or(String::new(), |c| format!("  \"{c}\""));
                println!(
                    "{}  {}  {} on {}  {}  {}{version}{was}{said}",
                    entry.seq, entry.at, entry.user, entry.computer, entry.action, entry.file_name
                );
            }
        }
        Command::PasswordSet {
            username,
            new_administrator,
        } => {
            // Before asking for the password, so that a slip of the hand is told at once.
            let users = vault.accounts()?;
            let wanted = username.to_lowercase();
            let known = users.iter().any(|u| u.username.to_lowercase() == wanted);
            if !known && !users.is_empty() && !new_administrator {
                let names: Vec<&str> = users.iter().map(|u| u.username.as_str()).collect();
                bail!(
                    "there is no user called {username}. There are: {}. To make a new \
                     administrator, add --new-administrator",
                    names.join(", ")
                );
            }
            vault.set_password(&username, &new_password()?)?;
            println!("{username} can now sign in with that password");
        }
        Command::AdminRestore { username } => {
            vault.restore_administrator(&actor()?, &username)?;
            println!("{username} is enabled and an administrator");
        }
        Command::UserList => {
            let groups = vault.groups()?;
            for user in vault.accounts()? {
                let names: Vec<&str> = groups
                    .iter()
                    .filter(|g| user.groups.contains(&g.id))
                    .map(|g| g.name.as_str())
                    .collect();
                let disabled = if user.enabled { "" } else { "  disabled" };
                println!("{}  {}{disabled}", user.username, names.join(", "));
            }
        }
        Command::AdminLog { limit } => {
            for entry in vault.admin_log(None, limit)? {
                println!(
                    "{}  {}  {} on {}  {}",
                    entry.id, entry.at, entry.user, entry.computer, entry.what
                );
            }
        }
        Command::KeyAdd { name, read_only } => {
            let actor = Actor {
                computer: name,
                ..actor()?
            };
            let key = vault.add_key(&actor, !read_only)?;
            eprintln!("Key for {}. It can't be shown again:", actor.computer);
            println!("{key}");
        }
        Command::KeyList => {
            for key in vault.keys()? {
                let access = if key.can_write {
                    "read and write"
                } else {
                    "read only"
                };
                let made = if key.signed_in {
                    "signed in"
                } else {
                    "key-add"
                };
                println!(
                    "{}  {}  {access}  {made}  since {}",
                    key.actor.computer, key.actor.user, key.created_at
                );
            }
        }
        Command::KeyRevoke { name } => {
            vault.revoke_key(&name)?;
            println!("The key for {name} no longer works");
        }
        Command::Verify => return Ok(report(&vault.verify()?)),
        Command::Backup { to } => {
            let health = vault.back_up(&to)?;
            println!(
                "Backed up to {}. All {} stored files were checked",
                to.display(),
                health.files_checked
            );
            return Ok(left_out(&health));
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// Says what a copy had to leave out.
fn left_out(health: &Health) -> ExitCode {
    for problem in &health.problems {
        eprintln!("NOT IN THE COPY: {problem}");
    }
    if health.problems.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// Never taken from the command line or the environment, where others could see it.
fn new_password() -> Result<String> {
    if io::stdin().is_terminal() {
        let first = rpassword::prompt_password("New password: ")?;
        if rpassword::prompt_password("The same again: ")? != first {
            bail!("the two are not the same, so nothing was changed");
        }
        return Ok(first);
    }
    let mut line = String::new();
    io::stdin().read_line(&mut line)?;
    // Windows programs may put a byte order mark in front of anything they pipe.
    let line = line.trim_start_matches('\u{feff}');
    Ok(line.trim_end_matches(['\r', '\n']).to_owned())
}

/// Doesn't open the vault, because a job must be able to report that the vault can't be opened.
fn run_job(vault: &Path, name: &str, command: &[String]) -> Result<ExitCode> {
    if !vault.is_dir() {
        bail!("there is no vault folder at {}", vault.display());
    }
    let (error, code) = match process::Command::new(&command[0])
        .args(&command[1..])
        .stderr(process::Stdio::piped())
        .spawn()
        .and_then(process::Child::wait_with_output)
    {
        Err(e) => (Some(format!("{} could not start: {e}", command[0])), 1),
        Ok(output) => {
            let text = String::from_utf8_lossy(&output.stderr);
            eprint!("{text}");
            if output.status.success() {
                (None, 0)
            } else {
                // The end is where programs say what went wrong.
                let mut last: Vec<_> = text.trim().lines().rev().take(3).collect();
                last.reverse();
                let reason = if last.is_empty() {
                    output.status.to_string()
                } else {
                    last.join(" ").chars().take(500).collect()
                };
                (Some(reason), output.status.code().unwrap_or(1))
            }
        }
    };
    if let Some(error) = &error {
        eprintln!("{name} failed: {error}");
    }
    vault::jobs::record(vault, name, Timestamp::now(), error)?;
    Ok(ExitCode::from(u8::try_from(code).unwrap_or(1)))
}

fn actor(user: Option<String>, computer: Option<String>) -> Result<Actor> {
    let user = user
        .or_else(|| env::var("USERNAME").ok())
        .or_else(|| env::var("USER").ok())
        .context("couldn't tell who you are; use --user")?;
    let computer =
        computer.unwrap_or_else(|| gethostname::gethostname().to_string_lossy().into_owned());
    Ok(Actor { user, computer })
}

fn file_name(path: &Path) -> Result<&str> {
    path.file_name()
        .and_then(|name| name.to_str())
        .with_context(|| format!("{} is not a usable file name", path.display()))
}

fn open(path: &Path) -> Result<File> {
    File::open(path).with_context(|| format!("opening {}", path.display()))
}

fn check_in_details(vault: &Vault, file: &Path, details: Details) -> Result<CheckIn> {
    let mut uses = details.uses;
    for reference in &mut uses {
        // A reference should record the version that was really used, which is the one on disk.
        let beside = file.with_file_name(&reference.name);
        if reference.version.is_none() && beside.try_exists()? {
            let Some(version) = working::matching_version(vault, &reference.name, &beside)? else {
                bail!(
                    "{} holds something that is not in the vault. Check it in or get it again first, or give the \
                     version that was used, as \"{}:VERSION\"",
                    beside.display(),
                    reference.name
                );
            };
            reference.version = Some(version.number);
        }
    }
    Ok(CheckIn {
        comment: details.comment,
        // Taken before the copy, so a file that is saved again halfway through is refused.
        expected: Some(working::checksum(file)?),
        references: (details.uses_nothing || !uses.is_empty()).then_some(uses),
        card: details.fields.into_iter().collect(),
        // Kept as they were: there is no model here to read them from.
        configurations: Default::default(),
    })
}

/// The version is safely stored by now, so trouble with the local copy is only a warning.
fn finish_check_in(file: &Path, version: &Version) -> Result<()> {
    println!("Stored {} as version {}", file_name(file)?, version.number);
    if let Err(e) = working::set_writable(file, false) {
        eprintln!("warning: {e:#}");
    }
    Ok(())
}

/// Uses a transition that asks who and when.
fn sign(vault: &Vault, actor: &Actor, name: &str, key: &'static str, signed: Signed) -> Result<()> {
    let date = match signed.date {
        Some(date) => date,
        None => vault.today()?,
    };
    let workflow = vault.workflow()?;
    let variables = vault.variables()?;
    let asks = workflow
        .transitions
        .iter()
        .filter(|t| t.key == key)
        .flat_map(|t| &t.asks);
    let values = asks.map(|ask| {
        let dated = variables
            .iter()
            .any(|v| v.name == ask.variable && v.kind == VariableType::Date);
        let value = if dated { &date } else { &signed.initials };
        (ask.variable.clone(), value.clone())
    });
    let said = Said {
        comment: None,
        values: values.collect(),
    };
    told(&vault.transition(actor, name, Which::Key(key), &said)?);
    Ok(())
}

fn change_state(vault: &Vault, actor: &Actor, name: &str, action: Action) -> Result<()> {
    told(&vault.change_state(actor, name, action)?);
    Ok(())
}

fn told(file: &FileInfo) {
    let revision = file
        .revision
        .map_or(String::new(), |r| format!(", revision {r}"));
    println!("{} is now {}{revision}", file.name, file.state_name);
}

fn print_card(card: &Card, variables: &[Variable]) {
    let released = card.released.as_ref();
    let line = |field: &str, value: &str| println!("{field:<18} {value}");
    line("File", &format!("{} v{}", card.name, card.version));
    line(
        "Part Number",
        card.part_number.as_deref().unwrap_or_default(),
    );
    line("State", &card.state_name);
    if card.unread {
        println!("{UNREAD}");
    }
    line(
        "Revision",
        &released.map_or(String::new(), |r| r.revision.to_string()),
    );
    line("Release Date", released.map_or("", |r| &r.at));
    for variable in variables {
        let name = &variable.name;
        let value = card.fields.get(name).or_else(|| card.worked_out.get(name));
        if !variable.retired || value.is_some() {
            line(&variable.name, value.map_or("", String::as_str));
        }
    }
}

/// Said where an empty list of references would look like there are none.
const UNREAD: &str =
    "Not read: added from File Explorer. Open it in SOLIDWORKS and check it in once";

fn print_used(used: Vec<UsedVersion>) {
    for u in used {
        println!("{}  v{}  x{}", u.name, u.version, u.quantity);
    }
}

fn report(health: &Health) -> ExitCode {
    println!("Checked {} stored files", health.files_checked);
    if health.problems.is_empty() {
        println!("No problems found");
        return ExitCode::SUCCESS;
    }
    for problem in &health.problems {
        eprintln!("PROBLEM: {problem}");
    }
    ExitCode::FAILURE
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_line_is_well_formed() {
        <Cli as clap::CommandFactory>::command().debug_assert();
    }

    #[test]
    fn reads_references() {
        let parsed = |text| parse_reference(text).map(|r| (r.name, r.version, r.quantity));
        let part = || "Part 1.SLDPRT".to_owned();
        assert_eq!(parsed("Part 1.SLDPRT"), Ok((part(), None, 1)));
        assert_eq!(parsed("Part 1.SLDPRT:3"), Ok((part(), Some(3), 1)));
        assert_eq!(parsed("Part 1.SLDPRT*4"), Ok((part(), None, 4)));
        assert_eq!(parsed("Part 1.SLDPRT:3*4"), Ok((part(), Some(3), 4)));
        for bad in ["a:", "a:x", "a:0", "a*0", "a*-1", "a*2:3"] {
            assert!(parse_reference(bad).is_err(), "{bad}");
        }
    }
}

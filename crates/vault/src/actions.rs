//! Actions on transitions, such as saving a PDF. The server only keeps the list of jobs and what
//! they made: a computer with SOLIDWORKS takes a job, does it on a copy and sends the result.

use std::io::Read;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::admin::check_name_of;
use crate::db::Tx;
use crate::vault::{find, find_live, find_version};
use crate::{Checksum, Error, FileKind, KeyInfo, Result, StateKind, Vault, name};

/// How long a computer has a job before another may take it.
pub const LEASE_MINUTES: u32 = 10;
/// After this many tries a job stays failed.
pub const MAX_ATTEMPTS: u32 = 3;
const MAX_ACTIONS: usize = 20;
const MAX_MESSAGE: usize = 1000;
const DEFAULT_PATTERN: &str = "{name}_R{revision}";
const PLACEHOLDERS: [&str; 5] = [
    "{name}",
    "{revision}",
    "{version}",
    "{part_number}",
    "{config}",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActionKind {
    Pdf,
    Stl,
    Step,
    DxfFlat,
    DxfBend,
    Macro,
}

impl ActionKind {
    /// The kinds of file it can be done to.
    fn files(self) -> &'static [FileKind] {
        match self {
            Self::Pdf => &[FileKind::Drawing],
            Self::Stl | Self::Step => &[FileKind::Part, FileKind::Assembly],
            Self::DxfFlat | Self::DxfBend => &[FileKind::Part],
            Self::Macro => &[
                FileKind::Part,
                FileKind::Assembly,
                FileKind::Drawing,
                FileKind::Other,
            ],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TransitionAction {
    pub id: i64,
    pub name: String,
    pub kind: ActionKind,
    pub applies_to: Vec<FileKind>,
    /// For "stl": "quality". For "macro": "file", "version" and "checksum".
    pub options: Map<String, Value>,
    pub name_pattern: String,
    pub enabled: bool,
    pub order: u32,
}

// Numbers in the options are never fractions, so equality is safe.
impl Eq for TransitionAction {}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActionInput {
    /// Left out, or below 1, for a new one.
    #[serde(default)]
    pub id: Option<i64>,
    pub name: String,
    pub kind: ActionKind,
    #[serde(default)]
    pub applies_to: Option<Vec<FileKind>>,
    #[serde(default)]
    pub options: Map<String, Value>,
    #[serde(default)]
    pub name_pattern: Option<String>,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default)]
    pub order: u32,
}

fn yes() -> bool {
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobState {
    Waiting,
    Running,
    Done,
    Skipped,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Job {
    pub id: i64,
    /// The name the file has now.
    pub file: String,
    pub version: u32,
    pub revision: Option<u32>,
    pub action: TransitionAction,
    pub state: JobState,
    pub attempts: u32,
    pub message: String,
    /// Who used the transition, and when.
    pub by: String,
    pub at: String,
    /// The computer that has it, while it is running.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub computer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lease_until: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Export {
    pub id: i64,
    pub job: i64,
    pub file: String,
    pub version: u32,
    pub revision: Option<u32>,
    pub action_id: i64,
    pub action_name: String,
    pub kind: ActionKind,
    pub name: String,
    pub checksum: Checksum,
    pub size: u64,
    pub by: String,
    pub at: String,
}

/// Checks the actions given for a transition. `old` are those it has now.
pub(crate) fn actions(
    tx: &Tx,
    given: &[ActionInput],
    old: &[TransitionAction],
) -> Result<Vec<TransitionAction>> {
    if given.len() > MAX_ACTIONS {
        return Err(Error::Invalid(format!(
            "a transition can't have more than {MAX_ACTIONS} actions"
        )));
    }
    let mut actions: Vec<TransitionAction> = Vec::new();
    for input in given {
        check_name_of("action", &input.name)?;
        let before = match input.id.filter(|id| *id > 0) {
            None => None,
            Some(id) => Some(old.iter().find(|a| a.id == id).ok_or_else(|| {
                Error::Invalid(format!("this transition has no action number {id}"))
            })?),
        };
        if before.is_some_and(|b| actions.iter().any(|a| a.id == b.id)) {
            return Err(Error::Invalid(format!("{} is listed twice", input.name)));
        }
        let allowed = input.kind.files();
        let applies_to = input.applies_to.clone().unwrap_or_else(|| allowed.to_vec());
        if applies_to.is_empty() || applies_to.iter().any(|kind| !allowed.contains(kind)) {
            return Err(Error::Invalid(format!(
                "{} can't be done to those kinds of file",
                input.name
            )));
        }
        let pattern = input.name_pattern.clone();
        let pattern = pattern.unwrap_or_else(|| DEFAULT_PATTERN.to_owned());
        check_pattern(&pattern)?;
        let options = options(tx, input, before)?;
        actions.push(TransitionAction {
            id: match before {
                Some(before) => before.id,
                None => tx.new_action_id()?,
            },
            name: input.name.clone(),
            kind: input.kind,
            applies_to,
            options,
            name_pattern: pattern,
            enabled: input.enabled,
            order: input.order,
        });
    }
    actions.sort_by_key(|a| a.order);
    for (order, action) in (1..).zip(&mut actions) {
        action.order = order;
    }
    Ok(actions)
}

fn check_pattern(pattern: &str) -> Result<()> {
    let mut sample = pattern.to_owned();
    for placeholder in PLACEHOLDERS {
        sample = sample.replace(placeholder, "x");
    }
    if sample.contains(['{', '}']) || name::check(&sample).is_err() {
        return Err(Error::Invalid(format!(
            "\"{pattern}\" can't name a file. It may use {}",
            PLACEHOLDERS.join(", ")
        )));
    }
    Ok(())
}

fn options(
    tx: &Tx,
    input: &ActionInput,
    before: Option<&TransitionAction>,
) -> Result<Map<String, Value>> {
    let given = &input.options;
    let allowed: &[&str] = match input.kind {
        ActionKind::Stl => &["quality"],
        ActionKind::Macro => &["file", "version", "checksum"],
        _ => &[],
    };
    if let Some(other) = given.keys().find(|key| !allowed.contains(&key.as_str())) {
        return Err(Error::Invalid(format!(
            "{} has no option \"{other}\"",
            input.name
        )));
    }
    let mut options = given.clone();
    match input.kind {
        ActionKind::Stl => {
            let quality = options.entry("quality").or_insert_with(|| "fine".into());
            if !matches!(quality.as_str(), Some("fine" | "coarse")) {
                return Err(Error::Invalid("quality is \"fine\" or \"coarse\"".into()));
            }
        }
        // One that is already there stays, whatever has happened to the macro's file since.
        ActionKind::Macro
            if !before.is_some_and(|b| b.kind == ActionKind::Macro && b.options == options) =>
        {
            check_macro(tx, &input.name, &options)?;
        }
        _ => {}
    }
    Ok(options)
}

/// A macro is a file in the vault, named with the exact released version and its checksum.
fn check_macro(tx: &Tx, action: &str, options: &Map<String, Value>) -> Result<()> {
    let file = options.get("file").and_then(Value::as_str);
    let version = options.get("version").and_then(Value::as_u64);
    let checksum = options.get("checksum").and_then(Value::as_str);
    let (Some(file), Some(version), Some(checksum)) = (file, version, checksum) else {
        return Err(Error::Invalid(format!(
            "{action} needs the macro's file, version and checksum"
        )));
    };
    let (id, file) = find_live(tx, file)?;
    let info = crate::vault::info(tx, &file)?;
    if info.state_kind != StateKind::Released {
        return Err(Error::Conflict(format!(
            "the macro {file} is {}, and has to be released",
            info.state_name
        )));
    }
    let number = u32::try_from(version).unwrap_or_default();
    let (_, found) = find_version(tx, id, &file, Some(number))?;
    let released = tx.revisions(id)?.iter().any(|r| r.version == number)
        || tx.released_as_written(id, number)?;
    if !released {
        return Err(Error::Conflict(format!(
            "version {number} of the macro {file} was never released"
        )));
    }
    if found.checksum.to_string() != checksum {
        return Err(Error::Conflict(format!(
            "that is not the checksum of version {number} of the macro {file}"
        )));
    }
    Ok(())
}

fn check_message(message: &str) -> Result<()> {
    if message.chars().count() > MAX_MESSAGE {
        return Err(Error::Invalid(format!(
            "a message can't be longer than {MAX_MESSAGE} characters"
        )));
    }
    Ok(())
}

/// The job, if this computer and user have it now.
fn held(tx: &Tx, key: &KeyInfo, id: i64) -> Result<Job> {
    let job = tx.job(id)?;
    let mine = job.state == JobState::Running
        && job.computer.as_deref() == Some(key.actor.computer.as_str())
        && tx.job_taker(id)?.as_deref() == Some(key.actor.user.as_str());
    if !mine {
        return Err(Error::Conflict(
            "that job isn't this computer's any more".into(),
        ));
    }
    Ok(job)
}

impl Vault {
    /// The jobs, oldest first, or only those in one state.
    pub fn export_jobs(&self, state: Option<JobState>) -> Result<Vec<Job>> {
        self.db.write(|tx| {
            tx.end_old_leases()?;
            tx.jobs(state)
        })
    }

    /// Gives a waiting job to the key's computer for a while.
    pub fn take_job(&self, key: &KeyInfo, id: i64) -> Result<Job> {
        self.db.write(|tx| {
            tx.end_old_leases()?;
            if tx.job(id)?.state != JobState::Waiting {
                return Err(Error::Conflict("that job isn't waiting".into()));
            }
            tx.take_job(id, &key.actor)?;
            tx.job(id)
        })
    }

    /// Gives the computer that has a job another lease from now, for work that takes long. It is
    /// not another attempt, and a lease that has ended can't be brought back.
    pub fn renew_job(&self, key: &KeyInfo, id: i64) -> Result<Job> {
        self.db.write(|tx| {
            tx.end_old_leases()?;
            held(tx, key, id)?;
            tx.renew_job(id)?;
            tx.job(id)
        })
    }

    /// Puts a job back for later, by the computer that has it, when it can't be started now. The
    /// take then doesn't count as an attempt. Once the lease has ended it does.
    pub fn give_back_job(&self, key: &KeyInfo, id: i64) -> Result<Job> {
        self.db.write(|tx| {
            tx.end_old_leases()?;
            held(tx, key, id)?;
            tx.give_back_job(id, &key.actor)?;
            tx.job(id)
        })
    }

    /// Keeps what a job made and marks it done.
    pub fn finish_job(
        &self,
        key: &KeyInfo,
        id: i64,
        file_name: &str,
        checksum: &Checksum,
        content: impl Read,
    ) -> Result<Export> {
        name::check(file_name)?;
        // Checked twice for the same reason as in `add`.
        self.db.read(|tx| held(tx, key, id))?;
        let stored = self.store.insert(content, Some(checksum))?;
        self.db.write(|tx| {
            tx.end_old_leases()?;
            held(tx, key, id)?;
            self.store.require(&stored)?;
            let export = tx.insert_export(id, file_name, stored, &key.actor)?;
            tx.end_job(id, JobState::Done, "")?;
            tx.export(export)
        })
    }

    /// There was nothing to do, such as a flat pattern of a part that isn't sheet metal.
    pub fn skip_job(&self, key: &KeyInfo, id: i64, message: &str) -> Result<Job> {
        check_message(message)?;
        self.db.write(|tx| {
            tx.end_old_leases()?;
            held(tx, key, id)?;
            tx.end_job(id, JobState::Skipped, message)?;
            tx.job(id)
        })
    }

    /// The job goes back to waiting, unless it has been tried often enough.
    pub fn fail_job(&self, key: &KeyInfo, id: i64, message: &str) -> Result<Job> {
        check_message(message)?;
        self.db.write(|tx| {
            tx.end_old_leases()?;
            let job = held(tx, key, id)?;
            let state = if job.attempts < MAX_ATTEMPTS {
                JobState::Waiting
            } else {
                JobState::Failed
            };
            tx.end_job(id, state, message)?;
            tx.job(id)
        })
    }

    /// Has a job done again. What it made before is kept.
    pub fn redo_job(&self, id: i64) -> Result<Job> {
        self.db.write(|tx| {
            tx.end_old_leases()?;
            if tx.job(id)?.state == JobState::Running {
                return Err(Error::Conflict("that job is running".into()));
            }
            tx.redo_job(id)?;
            tx.job(id)
        })
    }

    /// Everything that was made of a file, newest first.
    pub fn exports(&self, file: &str) -> Result<Vec<Export>> {
        self.db.read(|tx| tx.exports(find(tx, file)?.0))
    }

    pub fn export(&self, id: i64) -> Result<Export> {
        self.db.read(|tx| tx.export(id))
    }
}

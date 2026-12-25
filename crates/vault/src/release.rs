//! A release that brings new content along: the approval written into the files themselves, so
//! that their title blocks show it. The vault can't look into a file, so it takes new content only
//! as part of a release, made from the latest version by someone who may release it.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Read;

use serde::Deserialize;

use crate::configuration::{self, Configurations};
use crate::db::Tx;
use crate::vault::{find_live, find_version, transition};
use crate::workflow::{self, Effect, Said, Which};
use crate::{
    Checksum, ConfigurationValues, Error, FileInfo, KeyInfo, Result, Vault, Version, name,
};

/// Several files moved in one step, some of them with new content.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContentRelease {
    /// A transition that releases.
    pub transition: i64,
    pub files: Vec<String>,
    #[serde(default)]
    pub values: BTreeMap<String, String>,
    #[serde(default)]
    pub comment: Option<String>,
    /// The files among them that get new content, in the order that the content is sent.
    pub updates: Vec<ContentUpdate>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContentUpdate {
    pub name: String,
    /// The version that the content was made from, which must still be the latest.
    pub version: u32,
    /// The checksum of what that version held then, because it may have been replaced since.
    #[serde(default)]
    pub made_from: Option<Checksum>,
    pub checksum: Checksum,
    pub size: u64,
    /// What was put into the file, to hold against what the vault records.
    #[serde(default)]
    pub written: BTreeMap<String, String>,
    #[serde(default)]
    pub configurations: Option<ConfigurationValues>,
    #[serde(default)]
    pub active_configuration: Option<String>,
}

/// What may be said to have been written. The vault records the first five; the last two it works
/// out, and only the program knows how it put them.
const RECORDED: [&str; 5] = [
    "Checked By",
    "Checked Date",
    "Approved By",
    "Approved Date",
    "Revision",
];
const UNRECORDED: [&str; 2] = ["Watermark", "Project Path"];

impl Vault {
    /// Releases files and stores the new content of those that have some, all or nothing.
    /// `content` holds it, one update after the other. Returns the files in the order named.
    pub fn release_with_content(
        &self,
        key: &KeyInfo,
        change: &ContentRelease,
        mut content: impl Read,
    ) -> Result<Vec<FileInfo>> {
        // Checked twice for the same reason as in `add`.
        self.db.read(|tx| plan(tx, key, change))?;
        let mut stored = Vec::new();
        for update in &change.updates {
            let content = content.by_ref().take(update.size);
            stored.push(self.store.insert(content, Some(&update.checksum))?);
        }
        self.db.write(|tx| {
            stored.iter().try_for_each(|s| self.store.require(s))?;
            let mut files = plan(tx, key, change)?;
            let said = Said {
                comment: change.comment.clone(),
                values: change.values.clone(),
            };
            let which = Which::Id(change.transition);
            // What a file uses goes before it, so that it can be pointed at what that became.
            let mut replaced = HashMap::new();
            while !files.is_empty() {
                let waiting: Vec<_> = files.iter().map(|f| (f.id, f.version)).collect();
                let file = files.remove(crate::vault::next_to_move(tx, &waiting)?);
                let new = match file.update {
                    Some(at) => Some((stored[at], "Approval written into the file")),
                    None if file.uses.iter().any(|used| replaced.contains_key(used)) => {
                        let same = tx.version_row(file.version)?.1;
                        Some(((same.checksum, same.size), "References updated"))
                    }
                    None => None,
                };
                if let Some((content, what)) = new {
                    let comment = format!("{what}, from version {}", file.number);
                    let actor = &key.actor;
                    let id =
                        tx.insert_version(file.id, file.number + 1, content, &comment, actor)?;
                    let update = file.update.map(|at| &change.updates[at]);
                    copy_to(tx, file.version, id, update, &replaced)?;
                    tx.carry_unread(file.version, id)?;
                    tx.insert_written_from(id, file.version)?;
                    let action = match update {
                        Some(_) => "write_approval",
                        None => "update_references",
                    };
                    tx.insert_log(actor, action, file.id, Some(id))?;
                    replaced.insert(file.version, id);
                }
                let done = transition(tx, &key.actor, Some(key), &file.name, which, &said)
                    .map_err(|e| e.about(&file.name))?;
                if let Some(at) = file.update {
                    require_as_written(tx, file.id, &done, &change.updates[at].written)?;
                }
            }
            change
                .files
                .iter()
                .map(|name| crate::vault::info(tx, &find_live(tx, name)?.1))
                .collect()
        })
    }
}

/// A file that is about to move.
struct Moving {
    id: i64,
    name: String,
    /// Its latest version and that version's number.
    version: i64,
    number: u32,
    checksum: Checksum,
    uses: Vec<i64>,
    update: Option<usize>,
}

/// Looks over the whole request before anything is changed.
fn plan(tx: &Tx, key: &KeyInfo, change: &ContentRelease) -> Result<Vec<Moving>> {
    let workflow = tx.workflow()?;
    let wanted = workflow
        .transitions
        .iter()
        .find(|t| t.id == change.transition);
    let wanted = wanted.ok_or_else(|| Error::NotFound("there is no such transition".into()))?;
    if wanted.effect == Effect::None {
        return Err(Error::Invalid(format!(
            "\"{}\" releases nothing, so it takes no new content",
            wanted.name
        )));
    }
    if !workflow::permitted(tx, key, wanted)? {
        return Err(Error::Forbidden(format!(
            "you don't have the right to use \"{}\"",
            wanted.name
        )));
    }
    if change.updates.is_empty() {
        return Err(Error::Invalid("no file has new content".into()));
    }
    let mut files: Vec<Moving> = Vec::new();
    let mut seen = HashSet::new();
    for given in &change.files {
        let (id, name) = find_live(tx, given)?;
        if !seen.insert(id) {
            return Err(Error::Invalid(format!("{name} is named twice")));
        }
        let (version, latest): (i64, Version) = find_version(tx, id, &name, None)?;
        // Refused before anything is written into a file, not only when it is moved on.
        crate::vault::require_read(tx, &name, version)?;
        let uses = tx.reference_rows(version)?;
        files.push(Moving {
            id,
            name,
            version,
            number: latest.number,
            checksum: latest.checksum,
            uses: uses.into_iter().map(|row| row.0).collect(),
            update: None,
        });
    }
    for (at, update) in change.updates.iter().enumerate() {
        let key = name::key(&update.name);
        let file = files.iter_mut().find(|f| name::key(&f.name) == key);
        let Some(file) = file else {
            return Err(Error::Invalid(format!(
                "{} has new content but isn't among the files to release",
                update.name
            )));
        };
        if file.update.replace(at).is_some() {
            return Err(Error::Invalid(format!("{} has two contents", file.name)));
        }
        if file.number != update.version {
            return Err(Error::Conflict(format!(
                "\"{}\" has a version {} by now, so what was made from version {} can't be used",
                file.name, file.number, update.version
            )));
        }
        if update
            .made_from
            .is_some_and(|content| content != file.checksum)
        {
            return Err(Error::Conflict(format!(
                "version {} of \"{}\" has been replaced meanwhile, so what was made from it can't be \
                 used. Nothing was released; try again",
                file.number, file.name
            )));
        }
        for field in update.written.keys() {
            if !RECORDED.iter().chain(&UNRECORDED).any(|f| f == field) {
                return Err(Error::Invalid(format!(
                    "{field} isn't written into files by a release"
                )));
            }
        }
    }
    Ok(files)
}

/// Gives a new version what the one it was made from had. References to what also got a new
/// version go on to that one.
fn copy_to(
    tx: &Tx,
    from: i64,
    to: i64,
    update: Option<&ContentUpdate>,
    replaced: &HashMap<i64, i64>,
) -> Result<()> {
    let stated = update.map(|u| Configurations {
        configurations: u.configurations.clone(),
        active_configuration: u.active_configuration.clone(),
    });
    let recorded = configuration::next(
        tx.configurations(from)?,
        &stated.unwrap_or_default(),
        &tx.variable_names()?,
    )?;
    tx.insert_configurations(to, &recorded)?;
    for (child, _, quantity, used) in tx.reference_rows(from)? {
        let child = *replaced.get(&child).unwrap_or(&child);
        tx.insert_reference(to, child, quantity, &used)?;
    }
    tx.insert_card(to, &tx.card(from)?)?;
    Ok(())
}

/// The content was made before the step was taken, so what it says is checked afterwards: someone
/// may have sent the file back and had it approved again in between.
fn require_as_written(
    tx: &Tx,
    file: i64,
    done: &FileInfo,
    written: &BTreeMap<String, String>,
) -> Result<()> {
    let values = tx.file_values(file)?;
    for (field, value) in written {
        let recorded = match field.as_str() {
            "Revision" => done.revision.map(|r| r.to_string()).unwrap_or_default(),
            field if UNRECORDED.contains(&field) => continue,
            field => values.get(field).cloned().unwrap_or_default(),
        };
        if value != &recorded {
            return Err(Error::Conflict(format!(
                "\"{}\" says {field} \"{value}\", but it is \"{recorded}\" by now. Nothing was \
                 released; try again",
                done.name
            )));
        }
    }
    Ok(())
}

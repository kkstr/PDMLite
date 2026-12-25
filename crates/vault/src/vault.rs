//! The rules: who may do what to a file, and in which order things reach the disk.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::account::new_key;
use crate::admin::{initials, rights};
use crate::configuration::{self, Recorded};
use crate::db::{Db, Tx};
use crate::error::{Error, IoContext, Result};
use crate::store::{Store, sync_dir};
use crate::{
    Action, Actor, Card, CheckIn, Checksum, ConfiguredUse, Effect, FileInfo, FileKind, KeyInfo,
    LogEntry, MAX_COMMENT, Reference, Relocation, Revision, Right, Said, StateKind, Transition,
    UpdateDetails, UsedVersion, VariableType, Version, Which, WorkedOut, Workflow, WorkflowState,
    card, name, workflow,
};

const DATABASE: &str = "vault.db";
/// Named differently so that a backup can't be opened, and changed, as if it were the vault.
const BACKUP_DATABASE: &str = "backup.db";

/// The comment on a version that was added from File Explorer.
const DROPPED_COMMENT: &str = "Added from File Explorer";

pub struct Vault {
    pub(crate) db: Db,
    pub(crate) store: Store,
}

/// The result of re-reading everything in a vault.
#[derive(Debug)]
pub struct Health {
    pub files_checked: usize,
    pub problems: Vec<String>,
}

/// Which of the files that are still to move goes next: one that uses none of the others. Goes by
/// file, not by version, because what is recorded can be an earlier version of one of them. Each is
/// given with its latest version.
pub(crate) fn next_to_move(tx: &Tx, waiting: &[(i64, i64)]) -> Result<usize> {
    for (at, (_, version)) in waiting.iter().enumerate() {
        let mut free = true;
        for (used, ..) in tx.reference_rows(*version)? {
            let file = tx.version_row(used)?.0;
            free &= !waiting.iter().any(|(other, _)| *other == file);
        }
        if free {
            return Ok(at);
        }
    }
    // Files that use each other can only be taken in the order given.
    Ok(0)
}

impl Vault {
    /// Makes a new, empty vault. The folder must not exist yet, or be empty.
    pub fn create(root: &Path) -> Result<Self> {
        build_folder(root, |partial| {
            Store::create(partial)?;
            Db::create(&partial.join(DATABASE))
        })?;
        Self::open(root)
    }

    pub fn open(root: &Path) -> Result<Self> {
        let database = root.join(DATABASE);
        if !database.is_file() {
            return Err(if root.join(BACKUP_DATABASE).is_file() {
                Error::IsABackup(root.to_owned())
            } else {
                Error::NotAVault(root.to_owned())
            });
        }
        Ok(Self {
            db: Db::open(&database)?,
            store: Store::at(root),
        })
    }

    /// Whether a file could be stored now. This writes to disk, so don't ask more than needed.
    pub fn check_can_store(&self) -> Result<()> {
        self.store.probe()
    }

    /// Removes temporary files older than this that interrupted uploads left in the vault.
    pub fn clean_incoming(&self, older_than: Duration) -> Result<usize> {
        self.store.clean_incoming(older_than)
    }

    /// Adds a new file as version 1, checked in.
    pub fn add(
        &self,
        actor: &Actor,
        name: &str,
        content: impl Read,
        details: &CheckIn,
    ) -> Result<Version> {
        name::check(name)?;
        let key = name::key(name);
        let allowed = |tx: &Tx| {
            require_unused(tx, name)?;
            require_apart(tx, &[Place::new(name, "")], "")?;
            let mut card = BTreeMap::new();
            card::apply(&mut card, &details.card, &tx.variable_names()?)?;
            let references = details.references.as_deref().unwrap_or_default();
            let configurations = configuration::next(
                Recorded::default(),
                &details.configurations,
                &tx.variable_names()?,
            )?;
            Ok((resolve(tx, None, references)?, card, configurations))
        };

        // Checked before the copy so a refusal is quick, and again after it because things may have
        // changed meanwhile. Only the second check, in the same transaction as the change, counts.
        self.db.read(allowed)?;
        let stored = self.store.insert(content, details.expected.as_ref())?;
        self.db.write(|tx| {
            self.store.require(&stored)?;
            let (references, card, configurations) = allowed(tx)?;
            let workflow = tx.workflow()?;
            let uid = uuid::Uuid::new_v4().to_string();
            let file = tx.insert_file(&uid, name, &key, &workflow::start(&workflow)?.key)?;
            if card::is_numbered(&key) {
                tx.number_part(file)?;
            }
            let id = tx.insert_version(file, 1, stored, &details.comment, actor)?;
            tx.insert_configurations(id, &configurations)?;
            record(tx, actor, "add", file, id, &references, &card)
        })
    }

    /// Adds a file that was put into the vault folder in File Explorer, into the folder it lies
    /// in. Nobody has read it, so a SOLIDWORKS file is marked as such.
    pub fn add_dropped(
        &self,
        actor: &Actor,
        name: &str,
        folder: &str,
        content: impl Read,
        expected: Option<&Checksum>,
    ) -> Result<Version> {
        name::check(name)?;
        let key = name::key(name);
        let allowed = |tx: &Tx| {
            require_unused_anywhere(tx, name)?;
            let folder = folder_as_stored(tx, folder)?;
            if folder.split('/').any(|part| part.starts_with("~$")) {
                return Err(Error::Invalid("a folder name can't start with ~$".into()));
            }
            require_apart(tx, &[Place::new(name, &folder)], "")?;
            Ok(folder)
        };

        // Checked twice for the same reason as in `add`.
        self.db.read(allowed)?;
        let stored = self.store.insert(content, expected)?;
        self.db.write(|tx| {
            self.store.require(&stored)?;
            let folder = allowed(tx)?;
            let workflow = tx.workflow()?;
            let uid = uuid::Uuid::new_v4().to_string();
            let file = tx.insert_file(&uid, name, &key, &workflow::start(&workflow)?.key)?;
            if card::is_numbered(&key) {
                tx.number_part(file)?;
            }
            if !folder.is_empty() {
                tx.keep_folder(&folder)?;
                tx.set_folder(file, &folder)?;
            }
            let id = tx.insert_version(file, 1, stored, DROPPED_COMMENT, actor)?;
            if FileKind::of(name) != FileKind::Other {
                tx.mark_unread(id)?;
            }
            record(tx, actor, "add", file, id, &[], &BTreeMap::new())
        })
    }

    /// Reserves a file for the actor's computer and returns the version to work from.
    pub fn check_out(&self, actor: &Actor, name: &str) -> Result<Version> {
        self.db.write(|tx| {
            let (file, name) = find_live(tx, name)?;
            require_free(tx, file, &name)?;
            let file_info = info(tx, &name)?;
            if file_info.state_kind != StateKind::Editable {
                let state = file_info.state_name;
                return Err(Error::NotEditable { name, state });
            }
            let (id, version) = find_version(tx, file, &name, None)?;
            tx.insert_checkout(file, actor)?;
            tx.insert_log(actor, "check_out", file, Some(id))?;
            Ok(version)
        })
    }

    /// Stores new content as the next version and lets go of the file.
    pub fn check_in(
        &self,
        actor: &Actor,
        name: &str,
        content: impl Read,
        details: &CheckIn,
    ) -> Result<Version> {
        // Checked twice for the same reason as in `add`.
        self.db.read(|tx| next(tx, actor, name, details))?;
        let stored = self.store.insert(content, details.expected.as_ref())?;
        self.db.write(|tx| {
            self.store.require(&stored)?;
            let next = next(tx, actor, name, details)?;
            tx.delete_checkout(next.file)?;
            let number = next.latest.number + 1;
            let id = tx.insert_version(next.file, number, stored, &details.comment, actor)?;
            tx.insert_configurations(id, &next.configurations)?;
            // Only SOLIDWORKS says what a file uses. A check-in that doesn't has read nothing.
            if details.references.is_none() {
                tx.carry_unread(next.latest_id, id)?;
            }
            next.record(tx, actor, "check_in", id)
        })
    }

    /// Lets go of a file without a new version. `force` also releases another computer's hold.
    pub fn undo_check_out(&self, actor: &Actor, name: &str, force: bool) -> Result<()> {
        self.db.write(|tx| undo(tx, actor, name, force))
    }

    /// The same for someone who came in with a key. Forcing another user's check-out needs the
    /// right to administer. A key made by hand may do it, as it always could.
    pub fn undo_check_out_for(&self, key: &KeyInfo, name: &str, force: bool) -> Result<()> {
        self.db.write(|tx| {
            if force && key.user_id.is_some() {
                let (file, _) = find(tx, name)?;
                let others = tx
                    .checkout(file)?
                    .is_some_and(|held| held.user.to_lowercase() != key.actor.user.to_lowercase());
                if others && !rights(tx, key)?.contains(&Right::Admin) {
                    return Err(Error::Forbidden(
                        "only an administrator can undo someone else's check-out".into(),
                    ));
                }
            }
            undo(tx, &key.actor, name, force)
        })
    }

    /// Moves a file through one of the first six transitions, returning its new state and
    /// revision. This is for the server's own command line, which may use any of them.
    pub fn change_state(&self, actor: &Actor, name: &str, action: Action) -> Result<FileInfo> {
        self.transition(actor, name, Which::Action(action), &Said::default())
    }

    /// The same for any transition, with what goes with it.
    pub fn transition(
        &self,
        actor: &Actor,
        name: &str,
        which: Which,
        said: &Said,
    ) -> Result<FileInfo> {
        self.db
            .write(|tx| transition(tx, actor, None, name, which, said))
    }

    /// Moves a file through a transition for someone who came in with a key.
    pub fn transition_for(
        &self,
        key: &KeyInfo,
        name: &str,
        which: Which,
        said: &Said,
    ) -> Result<FileInfo> {
        self.db
            .write(|tx| transition(tx, &key.actor, Some(key), name, which, said))
    }

    /// Moves several files in one step, all or none. What a file uses goes before it.
    pub fn transition_many_for(
        &self,
        key: &KeyInfo,
        names: &[String],
        which: Which,
        said: &Said,
    ) -> Result<Vec<FileInfo>> {
        self.db.write(|tx| {
            let mut waiting = Vec::new();
            for name in names {
                let (file, name) = find_live(tx, name)?;
                let (version, _) = find_version(tx, file, &name, None)?;
                waiting.push((name, file, version));
            }
            while !waiting.is_empty() {
                let files: Vec<_> = waiting.iter().map(|w| (w.1, w.2)).collect();
                let (name, ..) = waiting.remove(next_to_move(tx, &files)?);
                // A refusal says which file it is about.
                transition(tx, &key.actor, Some(key), &name, which, said)
                    .map_err(|e| e.about(&name))?;
            }
            names
                .iter()
                .map(|name| info(tx, &find(tx, name)?.1))
                .collect()
        })
    }

    /// The day it is on this machine, for what the command line fills in.
    pub fn today(&self) -> Result<String> {
        self.db.read(|tx| tx.today())
    }

    /// The changes of state of a file, each with the version it was made on, oldest first.
    pub fn state_changes(&self, name: &str) -> Result<Vec<LogEntry>> {
        let uid = self.file(name)?.uid;
        let mut log = self.log(0)?;
        log.retain(|entry| entry.file_uid == uid && entry.transition.is_some());
        Ok(log)
    }

    /// Every release of a file, newest first. A minor edit repeats the revision it belongs to.
    pub fn revisions(&self, name: &str) -> Result<Vec<Revision>> {
        self.db.read(|tx| tx.revisions(find(tx, name)?.0))
    }

    /// The data card of a version, or of the latest if `number` is `None`.
    pub fn card(&self, name: &str, number: Option<u32>) -> Result<Card> {
        self.db.read(|tx| {
            let (file, name) = find(tx, name)?;
            let (id, version) = find_version(tx, file, &name, number)?;
            let file_info = info(tx, &name)?;
            let (mut fields, drawn) = full_card(tx, &name, id)?;
            // Who checked and approved: of the round the file is in for its latest version, and
            // for an older one as it was when that was released.
            if version.number == file_info.latest_version {
                fields.extend(tx.file_values(file)?);
            } else {
                fields.extend(tx.released_values(file, id)?.unwrap_or_default());
            }
            let mut worked_out = BTreeMap::new();
            for variable in tx.variables()?.into_iter().filter(|v| !v.retired) {
                let value = match variable.worked_out {
                    Some(WorkedOut::State) => file_info.state_name.clone(),
                    Some(WorkedOut::Folder) => file_info.folder.clone(),
                    None => continue,
                };
                if !value.is_empty() {
                    worked_out.insert(variable.name, value);
                }
            }
            let part_number = match drawn {
                Some(drawn) => info(tx, &drawn)?.part_number,
                None => file_info.part_number,
            };
            let released = tx.revisions(file)?;
            let configurations = tx.configurations(id)?;
            Ok(Card {
                configurations: configurations.values,
                active_configuration: configurations.active,
                version: version.number,
                unread: version.unread,
                state: file_info.state,
                state_key: file_info.state_key,
                state_name: file_info.state_name,
                state_kind: file_info.state_kind,
                part_number,
                released: released.into_iter().find(|r| r.version == version.number),
                fields,
                worked_out,
                name,
            })
        })
    }

    /// Every folder, including empty ones.
    pub fn folders(&self) -> Result<Vec<String>> {
        self.db.read(|tx| tx.folders())
    }

    /// Makes a folder and those above it, and returns it as stored. One that is there is fine.
    pub fn make_folder(&self, folder: &str) -> Result<String> {
        self.db.write(|tx| {
            let folder = folder_as_stored(tx, folder)?;
            if folder.is_empty() {
                return Err(Error::Invalid("give the folder a name".into()));
            }
            // How the names of lock files start.
            if folder.split('/').any(|part| part.starts_with("~$")) {
                return Err(Error::Invalid("a folder name can't start with ~$".into()));
            }
            require_apart(tx, &[], &folder)?;
            tx.keep_folder(&folder)?;
            Ok(folder)
        })
    }

    /// Removes an empty folder. Deleted files don't count, and bring it back if recovered.
    pub fn remove_folder(&self, folder: &str) -> Result<()> {
        self.db.write(|tx| {
            let folder = folder_as_stored(tx, folder)?;
            let key = name::key(&folder);
            if tx.folder(&key)?.is_none() {
                return Err(Error::NotFound(format!(
                    "there is no folder called {folder}"
                )));
            }
            let below = format!("{key}/");
            let inside = |other: &str| {
                let other = name::key(other);
                other == key || other.starts_with(&below)
            };
            if tx.files(false)?.iter().any(|file| inside(&file.folder))
                || tx
                    .folders()?
                    .iter()
                    .any(|other| name::key(other).starts_with(&below))
            {
                return Err(Error::Conflict(format!("{folder} is not empty")));
            }
            tx.delete_folder(&key)
        })
    }

    /// Moves a file that nothing uses to another folder, which is made if it isn't there.
    /// Returns the folder as stored.
    pub fn move_to(&self, actor: &Actor, name: &str, folder: &str) -> Result<String> {
        self.db.write(|tx| {
            let (file, name) = find_live(tx, name)?;
            let folder = folder_as_stored(tx, folder)?;
            let old = info(tx, &name)?.folder;
            if name::key(&folder) != name::key(&old) {
                let users = tx.current_users(file)?;
                if !users.is_empty() {
                    return Err(Error::NeedsUpdates {
                        name,
                        users: users.into_iter().map(|user| user.name).collect(),
                    });
                }
            }
            if folder != old {
                let place = Place {
                    was: Some((&name, &old)),
                    ..Place::new(&name, &folder)
                };
                require_apart(tx, &[place], "")?;
                tx.set_folder(file, &folder)?;
                tx.insert_log_was(actor, "move", file, &old)?;
            }
            Ok(folder)
        })
    }

    /// Every file, deleted or not, whose latest version uses this one.
    pub fn users(&self, name: &str) -> Result<Vec<FileInfo>> {
        self.db.read(|tx| tx.current_users(find(tx, name)?.0))
    }

    /// Renames and moves files, and stores a new version of everything that uses them, all or
    /// nothing. `content` holds the new content of each update, one after the other. The new
    /// versions keep the data card, the state and any release of the version they replace.
    pub fn relocate(
        &self,
        actor: &Actor,
        change: &Relocation,
        content: impl Read,
    ) -> Result<Vec<FileInfo>> {
        self.relocate_with(actor, change, &[], content)
    }

    /// `relocate` with more about the updates, one entry for each in the same order.
    pub fn relocate_with(
        &self,
        actor: &Actor,
        change: &Relocation,
        details: &[UpdateDetails],
        mut content: impl Read,
    ) -> Result<Vec<FileInfo>> {
        // Checked twice for the same reason as in `add`.
        self.db.read(|tx| plan(tx, change, details))?;
        let mut stored = Vec::new();
        for update in &change.updates {
            let content = content.by_ref().take(update.size);
            stored.push(self.store.insert(content, Some(&update.checksum))?);
        }
        self.db.write(|tx| {
            stored.iter().try_for_each(|s| self.store.require(s))?;
            let plan = plan(tx, change, details)?;
            let mut comments = Vec::new();
            for step in &plan.moves {
                let old = &step.old;
                if step.name != old.name {
                    tx.rename(step.file, &step.name, &name::key(&step.name))?;
                    tx.insert_log_was(actor, "rename", step.file, &old.name)?;
                    comments.push(format!("{} was renamed to {}", old.name, step.name));
                }
                if step.folder != old.folder {
                    tx.set_folder(step.file, &step.folder)?;
                    tx.insert_log_was(actor, "move", step.file, &old.folder)?;
                    comments.push(format!("{} was moved to /{}", step.name, step.folder));
                }
            }

            let comment = comments.join("; ");
            // From the version replaced to the new one. A version that used one of the others that
            // are replaced here goes on to use its replacement, so that the new versions fit together.
            let mut replaced = HashMap::new();
            for (update, stored) in plan.updates.iter().zip(stored) {
                let number = update.number + 1;
                let id = tx.insert_version(update.file, number, stored, &comment, actor)?;
                tx.carry_unread(update.version, id)?;
                replaced.insert(update.version, id);
            }
            let not_stated = UpdateDetails::default();
            for (at, update) in plan.updates.iter().enumerate() {
                let id = replaced[&update.version];
                let recorded = configuration::next(
                    tx.configurations(update.version)?,
                    &details.get(at).unwrap_or(&not_stated).configurations,
                    &tx.variable_names()?,
                )?;
                tx.insert_configurations(id, &recorded)?;
                for (child, _, quantity, used) in tx.reference_rows(update.version)? {
                    let child = *replaced.get(&child).unwrap_or(&child);
                    tx.insert_reference(id, child, quantity, &used)?;
                }
                tx.insert_card(id, &tx.card(update.version)?)?;
                let released = tx.revisions(update.file)?;
                if let Some(released) = released.iter().find(|r| r.version == update.number) {
                    let revision = tx.insert_revision(update.file, released.revision, id, actor)?;
                    tx.copy_values(update.version, revision)?;
                }
                tx.insert_log(actor, "update_references", update.file, Some(id))?;
            }
            plan.moves.iter().map(|m| info(tx, &m.name)).collect()
        })
    }

    /// Hides a file without losing anything. Refused while it is checked out or in
    /// use, and for anything that was ever released.
    pub fn delete(&self, actor: &Actor, name: &str) -> Result<()> {
        self.db.write(|tx| {
            let (file, name) = find_live(tx, name)?;
            require_free(tx, file, &name)?;
            if !tx.revisions(file)?.is_empty() {
                return Err(Error::EverReleased(name));
            }
            let users = tx.current_users(file)?;
            if let Some(parent) = users.into_iter().find(|user| !user.deleted) {
                let parent = parent.name;
                return Err(Error::StillUsed { name, parent });
            }
            tx.set_deleted(file, true)?;
            tx.insert_log(actor, "delete", file, None)
        })
    }

    /// Brings back a deleted file with its whole history. What it uses must be recovered first.
    pub fn recover(&self, actor: &Actor, name: &str) -> Result<()> {
        self.db.write(|tx| {
            let (file, name) = find(tx, name)?;
            match find_live(tx, &name) {
                Err(Error::Deleted(_)) => {}
                Err(e) => return Err(e),
                Ok(_) => return Err(Error::NotDeleted(name)),
            }
            for used in tx.references(find_version(tx, file, &name, None)?.0)? {
                find_live(tx, &used.name)?;
            }
            tx.set_deleted(file, false)?;
            // Its folder may have been removed, or made again with another spelling, meanwhile.
            let folder = folder_as_stored(tx, &info(tx, &name)?.folder)?;
            require_apart(tx, &[Place::new(&name, &folder)], "")?;
            tx.set_folder(file, &folder)?;
            tx.insert_log(actor, "recover", file, None)
        })
    }

    pub fn files(&self) -> Result<Vec<FileInfo>> {
        self.db.read(|tx| tx.files(false))
    }

    /// Files, not deleted, in which every word of `text` appears somewhere in the name, folder, part
    /// number or latest data card. Upper and lower case count as the same, in any alphabet.
    pub fn search(&self, text: &str) -> Result<Vec<FileInfo>> {
        let text = text.to_lowercase();
        let (mut files, values) = self
            .db
            .read(|tx| Ok((tx.files(false)?, tx.latest_card_values()?)))?;
        let mut cards: HashMap<String, String> = HashMap::new();
        for (uid, value) in values {
            // The line break keeps a word from matching across two fields.
            let card = cards.entry(uid).or_default();
            card.push('\n');
            card.push_str(&value.to_lowercase());
        }
        files.retain(|file| {
            let number = file.part_number.as_deref().unwrap_or_default();
            let card = cards.get(&file.uid).map_or("", String::as_str);
            let about = format!("{}\n{}\n{number}", file.name, file.folder).to_lowercase() + card;
            text.split_whitespace().all(|word| about.contains(word))
        });
        Ok(files)
    }

    pub fn deleted_files(&self) -> Result<Vec<FileInfo>> {
        self.db.read(|tx| tx.files(true))
    }

    /// A file's name as stored, who has it checked out, and whether it is deleted. Like everything
    /// that only looks, this also finds a file by a name it had before.
    pub fn file(&self, name: &str) -> Result<FileInfo> {
        self.db.read(|tx| info(tx, &find(tx, name)?.1))
    }

    /// Everything needed to open a version: the version itself first, then all it was built from,
    /// at every level. Refused if two versions of one file would be needed. The names are the ones
    /// that the content asks for, which for a renamed file can be a name it had before.
    pub fn with_references(
        &self,
        name: &str,
        number: Option<u32>,
    ) -> Result<Vec<(String, Version)>> {
        self.db.read(|tx| {
            let (file, name) = find(tx, name)?;
            let (id, version) = find_version(tx, file, &name, number)?;
            let mut rows = vec![(id, file)];
            let mut found = vec![(name, version)];
            let mut next = 0;
            while next < rows.len() {
                for (id, name, ..) in tx.reference_rows(rows[next].0)? {
                    let (file, version) = tx.version_row(id)?;
                    let known = rows.iter().position(|&(_, known)| known == file);
                    if let Some(at) = known
                        && rows[at].0 != id
                    {
                        let known = found[at].1.number;
                        return Err(Error::MixedVersions {
                            name,
                            first: known.min(version.number),
                            second: known.max(version.number),
                        });
                    }
                    // The same version can be needed under two names, by parents of different age.
                    let same = |other: &str| name::key(other) == name::key(&name);
                    if !found.iter().any(|(other, _)| same(other)) {
                        rows.push((id, file));
                        found.push((name, version));
                    }
                }
                next += 1;
            }
            Ok(found)
        })
    }

    /// Every version of a file, newest first.
    pub fn history(&self, name: &str) -> Result<Vec<Version>> {
        self.db.read(|tx| {
            let (file, _) = find(tx, name)?;
            Ok(tx.versions(file)?.into_iter().map(|(_, v)| v).collect())
        })
    }

    /// One version of a file, or the latest if `number` is `None`.
    pub fn version(&self, name: &str, number: Option<u32>) -> Result<Version> {
        self.db.read(|tx| {
            let (file, name) = find(tx, name)?;
            Ok(find_version(tx, file, &name, number)?.1)
        })
    }

    /// Writes what is stored under a checksum to `to`, checking it on the way.
    pub fn read_stored(&self, checksum: &Checksum, to: impl Write) -> Result<()> {
        self.store.read(checksum, to)
    }

    /// Writes a version's content to `to`, checking it on the way. After an error, throw away
    /// whatever was written.
    pub fn read(&self, version: &Version, to: impl Write) -> Result<()> {
        self.store.read(&version.checksum, to)
    }

    /// The exact versions a version was built from.
    pub fn references(&self, name: &str, number: Option<u32>) -> Result<Vec<UsedVersion>> {
        self.db.read(|tx| {
            let (file, name) = find(tx, name)?;
            tx.references(find_version(tx, file, &name, number)?.0)
        })
    }

    /// The same, with a row for each configuration of each file that is used.
    pub fn configured_references(
        &self,
        name: &str,
        number: Option<u32>,
    ) -> Result<Vec<ConfiguredUse>> {
        self.db.read(|tx| {
            let (file, name) = find(tx, name)?;
            tx.configured_references(find_version(tx, file, &name, number)?.0)
        })
    }

    /// Every version of another file that was built from this version.
    pub fn where_used(&self, name: &str, number: Option<u32>) -> Result<Vec<UsedVersion>> {
        self.db.read(|tx| {
            let (file, name) = find(tx, name)?;
            tx.referenced_by(find_version(tx, file, &name, number)?.0)
        })
    }

    /// The change log after entry `after`, oldest first. Pass 0 for all of it.
    pub fn log(&self, after: i64) -> Result<Vec<LogEntry>> {
        self.db.read(|tx| tx.log(after))
    }

    /// Makes a key that lets one computer in over the network. This is the only time it is shown.
    pub fn add_key(&self, actor: &Actor, can_write: bool) -> Result<String> {
        let key = new_key();
        self.db.write(|tx| {
            if tx
                .keys()?
                .iter()
                .any(|k| k.actor.computer == actor.computer)
            {
                return Err(Error::KeyExists(actor.computer.clone()));
            }
            tx.insert_key(&Self::key_hash(&key), actor, can_write)
        })?;
        Ok(key)
    }

    pub fn revoke_key(&self, computer: &str) -> Result<()> {
        if self.db.write(|tx| tx.revoke_key(computer))? {
            Ok(())
        } else {
            Err(Error::NoSuchKey(computer.to_owned()))
        }
    }

    pub fn keys(&self) -> Result<Vec<KeyInfo>> {
        self.db.read(|tx| tx.keys())
    }

    /// Who a key belongs to, or `None` if it is wrong or revoked.
    /// Says which user's key the work that follows is done with. History keeps that user's ID, and
    /// never one looked up from a name: a key made by hand can carry anybody's.
    pub fn act_for(&mut self, user: Option<i64>) {
        self.db.act_for(user);
    }

    pub fn authenticate(&self, key: &str) -> Result<Option<KeyInfo>> {
        let hash = Self::key_hash(key);
        let Some((found, used, note)) = self.db.read(|tx| tx.key(&hash))? else {
            return Ok(None);
        };
        if note {
            // Only for the list of signed-in computers, so a full disk mustn't stop downloads.
            let _ = self.db.write(|tx| tx.note_key_use(&hash));
        }
        if !used {
            // The new key of a sign-in has arrived, so the one it replaces can go.
            self.db
                .write(|tx| tx.use_key(&hash, &found.actor.computer))?;
        }
        Ok(Some(found))
    }

    pub(crate) fn key_hash(key: &str) -> Checksum {
        // A plain hash is enough because keys are long and random, unlike passwords.
        Checksum::of_bytes(key.as_bytes())
    }

    /// Re-reads every stored file against its checksum, and checks the database.
    pub fn verify(&self) -> Result<Health> {
        verify(&self.db, &self.store)
    }

    /// Copies the vault to a new folder. The folder only appears once the copy is complete and has
    /// been checked. The vault can stay in use meanwhile. The result names stored files that are damaged
    /// in the vault: those are not in the copy.
    pub fn back_up(&self, to: &Path) -> Result<Health> {
        copy(&self.db, &self.store, to, BACKUP_DATABASE)
    }

    /// Turns a backup into a working vault in a new folder. The backup is not changed. The result names
    /// stored files that are damaged in the backup: those are missing from the vault.
    pub fn restore(backup: &Path, to: &Path) -> Result<Health> {
        let database = backup.join(BACKUP_DATABASE);
        if !database.is_file() {
            return Err(Error::NotABackup(backup.to_owned()));
        }
        let db = Db::open_read_only(&database)?;
        copy(&db, &Store::at(backup), to, DATABASE)
    }
}

fn undo(tx: &Tx, actor: &Actor, name: &str, force: bool) -> Result<()> {
    let (file, name) = find(tx, name)?;
    let action = match require_checkout(tx, actor, file, &name) {
        Ok(()) => "undo_check_out",
        Err(Error::CheckedOut { .. }) if force => "force_undo_check_out",
        Err(e) => return Err(e),
    };
    tx.delete_checkout(file)?;
    tx.insert_log(actor, action, file, None)
}

/// Finds a file by its name, or by a name it had before. Returns the name it has now.
pub(crate) fn find(tx: &Tx, name: &str) -> Result<(i64, String)> {
    match find_present(tx, name) {
        Err(Error::Renamed { current, .. }) => find_present(tx, &current),
        other => other,
    }
}

/// Like `find`, but refuses names that are no longer in use.
fn find_present(tx: &Tx, name: &str) -> Result<(i64, String)> {
    let key = name::key(name);
    if let Some((id, file)) = tx.file(&key)? {
        return Ok((id, file.name));
    }
    let name = name.to_owned();
    Err(match tx.renamed(&key)? {
        Some(current) => Error::Renamed { name, current },
        None => Error::NoSuchFile(name),
    })
}

/// Refuses a name that a file has, or ever had.
fn require_unused(tx: &Tx, name: &str) -> Result<()> {
    match find_present(tx, name) {
        Err(Error::NoSuchFile(_)) => Ok(()),
        Err(e) => Err(e),
        // A deleted file keeps its name, so that recovering it can never fail.
        Ok((_, taken)) if info(tx, &taken)?.deleted => Err(Error::Deleted(taken)),
        Ok((_, taken)) => Err(Error::NameTaken(taken)),
    }
}

/// Like `require_unused`, and says where the file with the name is.
fn require_unused_anywhere(tx: &Tx, name: &str) -> Result<()> {
    let has = |file: &str| -> Result<Error> {
        let file = info(tx, file)?;
        let place = match file.folder.as_str() {
            "" => "at the top of the vault".to_owned(),
            folder => format!("in {folder}"),
        };
        let deleted = if file.deleted { ", deleted" } else { "" };
        Ok(Error::Conflict(format!(
            "the vault already has that name: \"{}\"{deleted}, {place}",
            file.name
        )))
    };
    match find_present(tx, name) {
        Err(Error::NoSuchFile(_)) => Ok(()),
        Err(Error::Renamed { current, .. }) => Err(has(&current)?),
        Err(e) => Err(e),
        Ok((_, taken)) => Err(has(&taken)?),
    }
}

pub(crate) fn info(tx: &Tx, name: &str) -> Result<FileInfo> {
    tx.file(&name::key(name))?
        .map(|(_, info)| info)
        .ok_or_else(|| Error::NoSuchFile(name.to_owned()))
}

/// Checks a folder, and keeps the spelling of folders that already exist, so that "projects" joins
/// "Projects".
fn folder_as_stored(tx: &Tx, folder: &str) -> Result<String> {
    let mut parts: Vec<String> = folder
        .split(['/', '\\'])
        .filter(|part| !part.is_empty())
        .map(str::to_owned)
        .collect();
    for part in &parts {
        name::check(part)?;
    }
    for depth in (1..=parts.len()).rev() {
        if let Some(known) = tx.folder(&name::key(&parts[..depth].join("/")))? {
            let known = known.split('/').map(str::to_owned);
            parts.splice(..depth, known);
            break;
        }
    }
    Ok(parts.join("/"))
}

/// Where a file is going to be, and its name and folder until now if it is in the vault.
struct Place<'a> {
    name: &'a str,
    folder: &'a str,
    was: Option<(&'a str, &'a str)>,
}

impl<'a> Place<'a> {
    fn new(name: &'a str, folder: &'a str) -> Self {
        let was = None;
        Self { name, folder, was }
    }
}

/// Refuses to put a file and a folder with the same name in one place, which Windows can't have.
/// `folder` is one that is made by itself. Where both are there already, from before this was
/// refused, they stay usable.
fn require_apart(tx: &Tx, places: &[Place], folder: &str) -> Result<()> {
    let path = |name: &str, folder: &str| match folder {
        "" => name::key(name),
        folder => name::key(&format!("{folder}/{name}")),
    };
    let refused = |path: &str| {
        Err(Error::Conflict(format!(
            "a file and a folder can't have the same name in one place: {path}"
        )))
    };
    let mut made = Vec::new();
    for folder in places.iter().map(|place| place.folder).chain([folder]) {
        let ends = folder.match_indices('/').map(|(end, _)| end);
        for end in ends.chain([folder.len()]).filter(|&end| end > 0) {
            if tx.folder(&name::key(&folder[..end]))?.is_none() {
                made.push(&folder[..end]);
            }
        }
    }
    for place in places {
        let new = path(place.name, place.folder);
        let stays = place
            .was
            .is_some_and(|(name, folder)| path(name, folder) == new);
        if made.iter().any(|folder| name::key(folder) == new)
            || (!stays && tx.folder(&new)?.is_some())
        {
            return refused(&new);
        }
    }
    for folder in made {
        let (above, last) = folder.rsplit_once('/').unwrap_or(("", folder));
        if let Some((_, there)) = tx.file(&name::key(last))?
            && !there.deleted
            && name::key(&there.folder) == name::key(above)
            && !places
                .iter()
                .any(|place| place.was.is_some_and(|(name, _)| name == there.name))
        {
            return refused(folder);
        }
    }
    Ok(())
}

/// What a relocation comes down to, once everything about it has been checked.
struct Plan {
    moves: Vec<PlannedMove>,
    /// In the same order as in the request.
    updates: Vec<PlannedUpdate>,
}

struct PlannedMove {
    file: i64,
    old: FileInfo,
    name: String,
    folder: String,
}

struct PlannedUpdate {
    file: i64,
    /// The row and number of the version that is replaced.
    version: i64,
    number: u32,
}

fn plan(tx: &Tx, change: &Relocation, details: &[UpdateDetails]) -> Result<Plan> {
    let extension = |name: &str| name::key(name.rsplit_once('.').map_or("", |(_, end)| end));
    let mut moves: Vec<PlannedMove> = Vec::new();
    // Files whose content has to change, with one of the reasons why.
    let mut users: Vec<(String, String)> = Vec::new();
    for step in &change.moves {
        let (file, name) = find_live(tx, &step.name)?;
        if moves.iter().any(|other| other.file == file) {
            return Err(Error::ListedTwice(name));
        }
        require_free(tx, file, &name)?;
        name::check(&step.new_name)?;
        if extension(&step.new_name) != extension(&name) {
            return Err(Error::TypeChanged(name));
        }
        let key = name::key(&step.new_name);
        if moves.iter().any(|other| name::key(&other.name) == key) {
            return Err(Error::ListedTwice(step.new_name.clone()));
        }
        match require_unused(tx, &step.new_name) {
            // Its own name, now or before.
            Err(Error::NameTaken(owner) | Error::Renamed { current: owner, .. })
                if owner == name => {}
            other => other?,
        }
        let old = info(tx, &name)?;
        let folder = folder_as_stored(tx, &step.folder)?;
        // Windows sees no difference between upper and lower case, so neither do the references.
        if key != name::key(&name) || name::key(&folder) != name::key(&old.folder) {
            let found = tx.current_users(file)?;
            users.extend(found.into_iter().map(|user| (user.name, name.clone())));
        }
        moves.push(PlannedMove {
            file,
            old,
            name: step.new_name.clone(),
            folder,
        });
    }
    let places: Vec<_> = moves
        .iter()
        .map(|step| Place {
            was: Some((&step.old.name, &step.old.folder)),
            ..Place::new(&step.name, &step.folder)
        })
        .collect();
    require_apart(tx, &places, "")?;

    let mut updates: Vec<PlannedUpdate> = Vec::new();
    let mut updated = Vec::new();
    for (at, update) in change.updates.iter().enumerate() {
        // Deleted files are updated too, so that they still work once they are recovered.
        let (file, name) = find_present(tx, &update.name)?;
        require_free(tx, file, &name)?;
        let (version, latest) = find_version(tx, file, &name, None)?;
        let made_from = details.get(at).and_then(|details| details.made_from);
        if latest.number != update.version
            || made_from.is_some_and(|content| content != latest.checksum)
            || !users.iter().any(|(user, _)| *user == name)
        {
            return Err(Error::Outdated(name));
        }
        if updated.contains(&name) {
            return Err(Error::ListedTwice(name));
        }
        updated.push(name);
        updates.push(PlannedUpdate {
            file,
            version,
            number: latest.number,
        });
    }
    users.retain(|(user, _)| !updated.contains(user));
    if let Some((_, name)) = users.first().cloned() {
        users.retain(|(_, used)| *used == name);
        return Err(Error::NeedsUpdates {
            name,
            users: users.into_iter().map(|(user, _)| user).collect(),
        });
    }
    Ok(Plan { moves, updates })
}

pub(crate) fn transition(
    tx: &Tx,
    actor: &Actor,
    key: Option<&KeyInfo>,
    name: &str,
    which: Which,
    said: &Said,
) -> Result<FileInfo> {
    let comment = said.comment.as_deref().map(str::trim);
    let comment = comment.filter(|c| !c.is_empty());
    if comment.is_some_and(|c| c.chars().count() > MAX_COMMENT) {
        return Err(Error::Invalid(format!(
            "a comment can't be longer than {MAX_COMMENT} characters"
        )));
    }
    let workflow = tx.workflow()?;
    let wanted = workflow
        .transitions
        .iter()
        .find(|t| match which {
            Which::Action(action) => t.key == action.key(),
            Which::Id(id) => t.id == id,
            Which::Key(key) => t.key == key,
        })
        .ok_or_else(|| Error::NotFound("there is no such transition".into()))?;
    let (file, name) = find_live(tx, name)?;
    // Before anything about the file, so that nothing is told to someone who may not.
    if let Some(key) = key
        && !workflow::permitted(tx, key, wanted)?
    {
        return Err(Error::Forbidden(format!(
            "you don't have the right to use \"{}\"",
            wanted.name
        )));
    }
    if wanted.retired {
        return Err(Error::Conflict(format!(
            "the transition \"{}\" has been retired",
            wanted.name
        )));
    }
    require_free(tx, file, &name)?;
    let FileInfo {
        state_key,
        state_name,
        revision,
        ..
    } = info(tx, &name)?;
    let state = |id: i64| workflow.states.iter().find(|s| s.id == id);
    let (Some(from), Some(to)) = (state(wanted.from), state(wanted.to)) else {
        return Err(Error::NotFound("that transition leads to nowhere".into()));
    };
    let action = wanted.key.replace('-', "_");
    if from.key != state_key {
        let now = workflow.states.iter().find(|s| s.key == state_key);
        if wanted.effect != Effect::None
            && from.kind == StateKind::Locked
            && now.is_some_and(|now| {
                now.kind == StateKind::Editable
                    && !workflow
                        .transitions
                        .iter()
                        .any(|t| !t.retired && t.effect != Effect::None && t.from == now.id)
            })
        {
            return Err(Error::Conflict(format!(
                "\"{name}\" is {state_name}. It has to be checked and approved first: release is \
                 possible from {}",
                from.name
            )));
        }
        return Err(Error::NotAllowed {
            name,
            state: state_name,
            action: wanted.key.replace('-', " "),
        });
    }
    let (version, _) = find_version(tx, file, &name, None)?;
    // A file nobody has read can be changed or retired, but not checked, approved or released.
    if wanted.effect != Effect::None || matches!(to.kind, StateKind::Locked | StateKind::Released) {
        require_read(tx, &name, version)?;
    }
    // A move that releases nothing may only lead back to Released for the version that was
    // released, whatever way the file took to get here.
    if wanted.effect == Effect::None && to.kind == StateKind::Released {
        let latest = tx.revisions(file)?.first().map(|r| r.version);
        if latest != Some(info(tx, &name)?.latest_version) {
            return Err(Error::Conflict(format!(
                "\"{name}\" can't go to {}, because its latest version was never released",
                to.name
            )));
        }
    }
    let revision = match wanted.effect {
        Effect::None => None,
        Effect::Release => Some(revision.map_or(0, |last| last + 1)),
        Effect::KeepRevision => Some(revision.ok_or_else(|| {
            Error::Conflict(format!(
                "\"{name}\" was never released, so there is no revision to keep"
            ))
        })?),
    };
    if wanted.comment_required && comment.is_none() {
        return Err(Error::Invalid(format!(
            "\"{}\" needs a comment",
            wanted.name
        )));
    }
    if wanted.not_by_checker {
        require_another_than_checker(tx, actor, file)?;
    }
    let mut changes = cleared(tx, &workflow, file, from, to)?;
    changes.extend(asked(tx, wanted, &said.values)?);
    for (variable, value) in &changes {
        tx.set_file_value(file, *variable, value)?;
    }
    if let Some(revision) = revision {
        require_released_references(tx, &name, version)?;
        require_values(tx, file, &name, version)?;
        let id = tx.insert_revision(file, revision, version, actor)?;
        tx.keep_values(id, file)?;
    }
    tx.set_state(file, &to.key)?;
    let names = [wanted.name.as_str(), &from.name, &to.name];
    let log = tx.insert_log_state(actor, &action, file, version, names, comment)?;
    for (variable, value) in &changes {
        tx.insert_log_value(log, *variable, value)?;
    }
    // In the same step as the change itself, so that neither is ever there without the other.
    let done = info(tx, &name)?;
    let kind = FileKind::of(&name);
    for action in &wanted.actions {
        if action.enabled && action.applies_to.contains(&kind) {
            let copy = serde_json::to_string(action).map_err(|e| Error::Invalid(e.to_string()))?;
            tx.insert_job(file, version, done.revision, &copy, actor)?;
        }
    }
    Ok(done)
}

/// The values a move takes away, as empty ones. Going back to be changed ends the round: a small
/// fix leaves the approval and has to be checked again, and anything else clears everything.
fn cleared(
    tx: &Tx,
    workflow: &Workflow,
    file: i64,
    from: &WorkflowState,
    to: &WorkflowState,
) -> Result<BTreeMap<i64, String>> {
    let mut cleared = BTreeMap::new();
    if to.kind != StateKind::Editable || from.kind == StateKind::Editable {
        return Ok(cleared);
    }
    let small_fix = matches!(from.kind, StateKind::Released | StateKind::Obsolete)
        && workflow::releases_from(workflow, to.id) == HashSet::from([true]);
    let set = tx.file_values(file)?;
    for variable in tx.variables()? {
        if set.contains_key(&variable.name) && (!small_fix || variable.round == "checked") {
            cleared.insert(variable.id, String::new());
        }
    }
    Ok(cleared)
}

/// Checks the values given with a transition against what it asks.
fn asked(
    tx: &Tx,
    transition: &Transition,
    values: &BTreeMap<String, String>,
) -> Result<BTreeMap<i64, String>> {
    let variables = tx.variables()?;
    let mut given = BTreeMap::new();
    for (name, value) in values {
        let id = tx.variable_named(name)?;
        let Some(ask) = transition.asks.iter().find(|a| Some(a.variable_id) == id) else {
            return Err(Error::Invalid(format!(
                "\"{}\" doesn't ask for {name}",
                transition.name
            )));
        };
        given.insert(ask.variable_id, value.trim().to_owned());
    }
    let mut changes = BTreeMap::new();
    for ask in &transition.asks {
        let value = given.remove(&ask.variable_id).unwrap_or_default();
        if value.is_empty() {
            if ask.required {
                return Err(Error::Invalid(format!("{} is missing", ask.label)));
            }
            continue;
        }
        let variable = variables.iter().find(|v| v.id == ask.variable_id);
        let value = match variable.map(|v| v.kind) {
            Some(VariableType::Date) => {
                if !tx.is_past_date(&value)? {
                    return Err(Error::Invalid(format!(
                        "{} needs a date as YYYY-MM-DD, not in the future",
                        ask.label
                    )));
                }
                value
            }
            Some(VariableType::Text) => initials(&ask.label, &value)?,
            _ if value.chars().count() <= 200 && !value.chars().any(char::is_control) => value,
            _ => return Err(Error::Invalid(format!("{} can't be used", ask.label))),
        };
        changes.insert(ask.variable_id, value);
    }
    Ok(changes)
}

pub(crate) fn require_read(tx: &Tx, name: &str, version: i64) -> Result<()> {
    if tx.is_unread(version)? {
        return Err(Error::Unread(name.to_owned()));
    }
    Ok(())
}

fn require_another_than_checker(tx: &Tx, actor: &Actor, file: i64) -> Result<()> {
    let values = tx.file_values(file)?;
    for variable in tx.variables()? {
        if variable.round != "checked" || !values.contains_key(&variable.name) {
            continue;
        }
        let Some((id, name)) = tx.value_setter(file, variable.id)? else {
            continue;
        };
        let same = match (id, tx.acting()) {
            (Some(a), Some(b)) => a == b,
            _ => name.to_lowercase() == actor.user.to_lowercase(),
        };
        if same {
            return Err(Error::Forbidden(
                "this has to be done by someone else than who checked the file".into(),
            ));
        }
    }
    Ok(())
}

/// The values of a version's card, and the file that a drawing takes its blanks from.
fn full_card(
    tx: &Tx,
    name: &str,
    version: i64,
) -> Result<(BTreeMap<String, String>, Option<String>)> {
    let mut fields = tx.card(version)?;
    // A drawing fills its blanks from what it draws. With several references there is no
    // telling which one that is, so then it only shows its own fields.
    if card::is_drawing(name)
        && let [drawn] = tx.references(version)?.as_slice()
    {
        let (file, _) = find(tx, &drawn.name)?;
        let (id, _) = find_version(tx, file, &drawn.name, Some(drawn.version))?;
        for (field, value) in tx.card(id)? {
            fields.entry(field).or_insert(value);
        }
        return Ok((fields, Some(drawn.name.clone())));
    }
    Ok((fields, None))
}

/// Refuses a release while a variable that must be filled in is empty.
fn require_values(tx: &Tx, file: i64, name: &str, version: i64) -> Result<()> {
    let kind = FileKind::of(name);
    let (mut fields, _) = full_card(tx, name, version)?;
    fields.extend(tx.file_values(file)?);
    let problems: Vec<String> = tx
        .variables()?
        .into_iter()
        .filter(|v| v.required_for_release && !v.retired && v.applies_to.contains(&kind))
        .filter(|v| !fields.contains_key(&v.name))
        .map(|v| format!("{} is empty", v.name))
        .collect();
    if problems.is_empty() {
        Ok(())
    } else {
        Err(Error::NotReady {
            name: name.to_owned(),
            problems,
        })
    }
}

/// A release must only rest on released parts, in the very versions that were released.
/// Looking one level down is enough, because each part was checked in the same way.
fn require_released_references(tx: &Tx, name: &str, version: i64) -> Result<()> {
    let mut problems = Vec::new();
    for used in tx.references(version)? {
        let (file, _) = find(tx, &used.name)?;
        let used_info = info(tx, &used.name)?;
        let revisions = tx.revisions(file)?;
        if used_info.state_kind != StateKind::Released {
            problems.push(format!("{} is {}", used.name, used_info.state_name));
        } else if !revisions.iter().any(|r| r.version == used.version)
            && !tx.released_as_written(file, used.version)?
        {
            problems.push(format!(
                "it uses version {} of {}, which was never released",
                used.version, used.name
            ));
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(Error::NotReady {
            name: name.to_owned(),
            problems,
        })
    }
}

/// Like `find_present`, for changes and new references, which a deleted file can't take part in.
pub(crate) fn find_live(tx: &Tx, name: &str) -> Result<(i64, String)> {
    let (id, name) = find_present(tx, name)?;
    if info(tx, &name)?.deleted {
        return Err(Error::Deleted(name));
    }
    Ok((id, name))
}

fn require_free(tx: &Tx, file: i64, name: &str) -> Result<()> {
    match tx.checkout(file)? {
        None => Ok(()),
        Some(held) => Err(Error::CheckedOut {
            name: name.to_owned(),
            user: held.user,
            computer: held.computer,
        }),
    }
}

pub(crate) fn find_version(
    tx: &Tx,
    file: i64,
    name: &str,
    number: Option<u32>,
) -> Result<(i64, Version)> {
    tx.version(file, number)?
        .ok_or_else(|| Error::NoSuchVersion {
            name: name.to_owned(),
            number: number.unwrap_or(1),
        })
}

/// A check-out belongs to one computer, so the same person can't overwrite their own work.
fn require_checkout(tx: &Tx, actor: &Actor, file: i64, name: &str) -> Result<()> {
    match tx.checkout(file)? {
        None => Err(Error::NotCheckedOut(name.to_owned())),
        Some(held)
            if held.computer != actor.computer || other_user(tx, &held.user, &actor.user)? =>
        {
            Err(Error::CheckedOut {
                name: name.to_owned(),
                user: held.user,
                computer: held.computer,
            })
        }
        Some(_) => Ok(()),
    }
}

/// Whether two names are two different users. Names that aren't users, such as those of keys made
/// by hand, don't count, so for them the computer alone decides.
fn other_user(tx: &Tx, holder: &str, actor: &str) -> Result<bool> {
    Ok(holder.to_lowercase() != actor.to_lowercase()
        && tx.login(holder)?.is_some()
        && tx.login(actor)?.is_some())
}

/// What a check-in is going to store, once it is allowed.
pub(crate) struct Next {
    pub file: i64,
    pub name: String,
    pub latest_id: i64,
    pub latest: Version,
    pub references: Vec<(i64, u32, String)>,
    pub card: BTreeMap<String, String>,
    pub configurations: Recorded,
}

/// Whether the actor may check a file in, and what that then stores.
pub(crate) fn next(tx: &Tx, actor: &Actor, name: &str, details: &CheckIn) -> Result<Next> {
    let (file, name) = find_present(tx, name)?;
    require_checkout(tx, actor, file, &name)?;
    let (latest_id, latest) = find_version(tx, file, &name, None)?;
    let references = match &details.references {
        Some(references) => resolve(tx, Some(file), references)?,
        None if tx.references(latest_id)?.is_empty() => Vec::new(),
        None => return Err(Error::ReferencesNotStated(name)),
    };
    let mut card = tx.card(latest_id)?;
    card::apply(&mut card, &details.card, &tx.variable_names()?)?;
    let configurations = configuration::next(
        tx.configurations(latest_id)?,
        &details.configurations,
        &tx.variable_names()?,
    )?;
    Ok(Next {
        file,
        name,
        latest_id,
        latest,
        references,
        card,
        configurations,
    })
}

impl Next {
    /// Adds what belongs to the version and logs it.
    pub fn record(&self, tx: &Tx, actor: &Actor, action: &str, version: i64) -> Result<Version> {
        record(
            tx,
            actor,
            action,
            self.file,
            version,
            &self.references,
            &self.card,
        )
    }
}

/// Turns reference names into (version row, quantity, configuration), refusing anything not in
/// the vault.
fn resolve(
    tx: &Tx,
    parent: Option<i64>,
    references: &[Reference],
) -> Result<Vec<(i64, u32, String)>> {
    // The file, its configuration without regard to case, and the version.
    let mut seen: Vec<(i64, String, i64)> = Vec::new();
    let mut resolved = Vec::new();
    for reference in references {
        let (file, name) = find_live(tx, &reference.name)?;
        if Some(file) == parent {
            return Err(Error::SelfReference(name));
        }
        let used = reference.configuration.clone().unwrap_or_default();
        if !used.is_empty() {
            configuration::check_name(&used)?;
        }
        let key = used.to_lowercase();
        if seen.iter().any(|(other, c, _)| *other == file && *c == key) {
            return Err(Error::DuplicateReference(name));
        }
        if reference.quantity == 0 {
            return Err(Error::ZeroQuantity(name));
        }
        let (version, _) = find_version(tx, file, &name, reference.version)?;
        if seen
            .iter()
            .any(|&(other, _, v)| other == file && v != version)
        {
            return Err(Error::Invalid(format!(
                "\"{name}\" is listed at two different versions"
            )));
        }
        seen.push((file, key, version));
        resolved.push((version, reference.quantity, used));
    }
    Ok(resolved)
}

/// Adds everything that belongs to a new version, and logs it.
fn record(
    tx: &Tx,
    actor: &Actor,
    action: &str,
    file: i64,
    version: i64,
    references: &[(i64, u32, String)],
    card: &BTreeMap<String, String>,
) -> Result<Version> {
    for (child, quantity, configuration) in references {
        tx.insert_reference(version, *child, *quantity, configuration)?;
    }
    tx.insert_card(version, card)?;
    tx.insert_log(actor, action, file, Some(version))?;
    Ok(find_version(tx, file, "", None)?.1)
}

fn verify(db: &Db, store: &Store) -> Result<Health> {
    let mut problems = db.problems()?;
    let checksums = db.read(|tx| tx.checksums())?;
    for checksum in &checksums {
        problems.extend(store.check(checksum)?.map(|problem| problem.to_string()));
    }
    Ok(Health {
        files_checked: checksums.len(),
        problems,
    })
}

/// Backup and restore are the same job: a verified copy into a new folder. A stored file that can't be
/// read whole is left out and named among the problems, so that one doesn't cost all the others.
fn copy(db: &Db, store: &Store, to: &Path, database: &str) -> Result<Health> {
    build_folder(to, |partial| {
        // The database goes first. Content is removed no sooner than a day after it was replaced,
        // so what this snapshot mentions is still there to be copied, even if check-ins continue.
        let path = partial.join(database);
        db.snapshot(&path)?;
        fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .and_then(|file| file.sync_all())
            .at(&path)?;

        let new_db = Db::open_read_only(&path)?;
        let new_store = Store::create(partial)?;
        let mut left_out = Vec::new();
        for checksum in new_db.read(|tx| tx.checksums())? {
            let copied = store
                .open(&checksum)
                .and_then(|file| new_store.insert(file, Some(&checksum)));
            if let Err(error) = copied {
                // Name the damaged original rather than the copy. When the original is whole, it was
                // the copying that failed, as on a full disk.
                match store.check(&checksum) {
                    Ok(None) => return Err(error),
                    Ok(Some(damage)) | Err(damage) => left_out.push(damage.to_string()),
                }
            }
        }

        let health = verify(&new_db, &new_store)?;
        if health.problems.len() != left_out.len() {
            return Err(Error::BadCopy(health.problems.join("; ")));
        }
        Ok(Health {
            problems: left_out,
            ..health
        })
    })
}

/// Fills a folder under a temporary name and renames it when finished, so a half-made vault or
/// backup can never be mistaken for a real one.
fn build_folder<T>(to: &Path, fill: impl FnOnce(&Path) -> Result<T>) -> Result<T> {
    let to = &std::path::absolute(to).at(to)?;
    let in_use = || Error::DestinationInUse(to.clone());
    if to.exists() && !is_empty_folder(to)? {
        return Err(in_use());
    }
    let parent: PathBuf = to.parent().ok_or_else(in_use)?.to_owned();
    fs::create_dir_all(&parent).at(&parent)?;
    let partial = tempfile::Builder::new()
        .prefix(".pdm-unfinished-")
        .tempdir_in(&parent)
        .at(&parent)?;

    let result = fill(partial.path())?;

    sync_dir(partial.path())?;
    if to.exists() {
        // Fails, rather than deleting anything, if something was put there meanwhile.
        fs::remove_dir(to).at(to)?;
    }
    fs::rename(partial.path(), to).at(to)?;
    // Renamed, so there is nothing left for the temporary folder to clean up.
    let _ = partial.keep();
    sync_dir(&parent)?;
    Ok(result)
}

fn is_empty_folder(path: &Path) -> Result<bool> {
    Ok(path.is_dir() && fs::read_dir(path).at(path)?.next().is_none())
}

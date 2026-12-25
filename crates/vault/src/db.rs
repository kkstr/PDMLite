//! Every line of SQL lives here, so a later move to another database touches only this module.
//! The rules about what is allowed are in `vault.rs`.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

mod accounts;
mod actions;
mod configurations;
mod fields;
mod overwritten;
mod variables;
mod workflow;

pub(crate) use overwritten::Bound;

use rusqlite::types::{Assign, FromSql, FromSqlError, FromSqlResult, ToSql, ValueRef};
use rusqlite::{
    Connection, OpenFlags, OptionalExtension, Row, Transaction, TransactionBehavior, params,
};

use crate::{
    Actor, Checkout, Checksum, ConfiguredUse, Error, FileInfo, KeyInfo, LogEntry, Result, Revision,
    UsedVersion, Version, Workflow,
};

/// Marks the database file as a PDMLite vault ("PDML").
const APPLICATION_ID: i32 = 0x5044_4D4C;
/// Entry N takes a vault from schema version N to N + 1.
const MIGRATIONS: &[&str] = &[
    include_str!("schema_1.sql"),
    include_str!("schema_2.sql"),
    include_str!("schema_3.sql"),
    include_str!("schema_4.sql"),
    include_str!("schema_5.sql"),
    include_str!("schema_6.sql"),
    include_str!("schema_7.sql"),
    include_str!("schema_8.sql"),
    include_str!("schema_9.sql"),
    include_str!("schema_10.sql"),
    include_str!("schema_11.sql"),
    include_str!("schema_12.sql"),
    include_str!("schema_13.sql"),
    include_str!("schema_14.sql"),
    include_str!("schema_15.sql"),
    include_str!("schema_16.sql"),
];

/// The migration after which the owner of older vaults becomes a user.
const USERS: usize = 6;
/// The migration after which the folders that files are in are recorded.
const FOLDERS: usize = 7;
/// The migration after which checking and approving, and k's fields, are there.
const FIELDS: usize = 11;

pub(crate) struct Db {
    connection: Connection,
    /// The user whose key is at work, to be kept with new rows of history.
    acting: Option<i64>,
}

impl Db {
    pub fn create(path: &Path) -> Result<()> {
        let db = Self {
            connection: Connection::open(path)?,
            acting: None,
        };
        db.set_up()?;
        db.write(|tx| Ok(tx.0.pragma_update(None, "application_id", APPLICATION_ID)?))?;
        db.migrate()?;
        db.connection.close().map_err(|(_, e)| e)?;
        Ok(())
    }

    /// Opens an existing vault, bringing an older schema up to date.
    pub fn open(path: &Path) -> Result<Self> {
        let db = Self::connect(path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        db.set_up()?;
        db.migrate()?;
        Ok(db)
    }

    /// Opens a backup without being able to change it.
    pub fn open_read_only(path: &Path) -> Result<Self> {
        Self::connect(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
    }

    fn connect(path: &Path, access: OpenFlags) -> Result<Self> {
        let db = Self {
            connection: Connection::open_with_flags(
                path,
                access | OpenFlags::SQLITE_OPEN_NO_MUTEX,
            )?,
            acting: None,
        };
        let id: i32 = db
            .connection
            .pragma_query_value(None, "application_id", |row| row.get(0))?;
        if id != APPLICATION_ID {
            return Err(Error::NotAVault(path.to_owned()));
        }
        db.schema_version()?;
        Ok(db)
    }

    fn set_up(&self) -> Result<()> {
        self.connection.busy_timeout(Duration::from_secs(10))?;
        self.connection.pragma_update(None, "journal_mode", "WAL")?;
        // FULL makes each commit survive a power cut, not just a crash of the program.
        self.connection.pragma_update(None, "synchronous", "FULL")?;
        self.connection.pragma_update(None, "foreign_keys", true)?;
        Ok(())
    }

    fn schema_version(&self) -> Result<u32> {
        let found = self
            .connection
            .pragma_query_value(None, "user_version", |row| row.get(0))?;
        let known = MIGRATIONS.len() as u32;
        if found > known {
            return Err(Error::TooNew { found, known });
        }
        Ok(found)
    }

    fn migrate(&self) -> Result<()> {
        if self.schema_version()? as usize == MIGRATIONS.len() {
            return Ok(());
        }
        self.write(|tx| {
            // Read again now that no other program can be migrating at the same time.
            let from = self.schema_version()? as usize;
            for (step, migration) in MIGRATIONS.iter().enumerate().skip(from) {
                tx.0.execute_batch(migration)?;
                match step {
                    USERS => tx.migrate_owner()?,
                    FOLDERS => tx.migrate_folders()?,
                    _ => {}
                }
            }
            // Once every table is there, because it saves the workflow as this program knows it.
            if from <= FIELDS {
                tx.migrate_fields()?;
            }
            tx.0.pragma_update(None, "user_version", MIGRATIONS.len() as u32)?;
            Ok(())
        })
    }

    /// Runs `work` as one all-or-nothing change, with no other writer in between.
    pub fn write<T>(&self, work: impl FnOnce(&Tx) -> Result<T>) -> Result<T> {
        // SQLite gives up on a wait after a while, however fast the others are. So those in this
        // program queue here, and SQLite only has to keep other programs apart. Nothing is left
        // half done by a thread that panicked, because its transaction was undone.
        static WRITING: Mutex<()> = Mutex::new(());
        let _turn = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
        self.run(TransactionBehavior::Immediate, work)
    }

    /// Runs `work` against one unchanging view of the database.
    pub fn read<T>(&self, work: impl FnOnce(&Tx) -> Result<T>) -> Result<T> {
        self.run(TransactionBehavior::Deferred, work)
    }

    pub fn act_for(&mut self, user: Option<i64>) {
        self.acting = user;
    }

    fn run<T>(
        &self,
        behavior: TransactionBehavior,
        work: impl FnOnce(&Tx) -> Result<T>,
    ) -> Result<T> {
        // Dropping the transaction without committing, on any error, undoes it.
        let tx = Tx(
            Transaction::new_unchecked(&self.connection, behavior)?,
            self.acting,
        );
        let result = work(&tx)?;
        tx.0.commit()?;
        Ok(result)
    }

    /// Writes a consistent copy of the whole database to a new file.
    pub fn snapshot(&self, to: &Path) -> Result<()> {
        let to = to.to_str().ok_or_else(|| Error::InvalidName {
            name: to.display().to_string(),
            reason: "it is not valid Unicode",
        })?;
        self.connection.execute("VACUUM INTO ?1", [to])?;
        Ok(())
    }

    /// The database's own consistency checks. Empty when all is well.
    pub fn problems(&self) -> Result<Vec<String>> {
        let mut check = self.connection.prepare("PRAGMA integrity_check")?;
        let mut problems = check
            .query_map([], |row| row.get(0))?
            .collect::<rusqlite::Result<Vec<String>>>()?;
        problems.retain(|line| line != "ok");

        let mut check = self.connection.prepare("PRAGMA foreign_key_check")?;
        let mut rows = check.query([])?;
        while let Some(row) = rows.next()? {
            let table: String = row.get(0)?;
            problems.push(format!("a row in {table} points to something missing"));
        }
        Ok(problems)
    }
}

pub(crate) struct Tx<'a>(Transaction<'a>, Option<i64>);

const VERSION: &str =
    "v.id, v.number, v.checksum, v.size, v.comment, v.created_at, v.user, v.computer,
    EXISTS (SELECT 1 FROM unread_versions u WHERE u.version_id = v.id)";

const FILES: &str = "
    SELECT f.uid, f.name, (SELECT max(number) FROM versions WHERE file_id = f.id),
           f.deleted_at IS NOT NULL, c.user, c.computer, c.at, f.id,
           f.state, (SELECT max(revision) FROM revisions WHERE file_id = f.id),
           f.part_number, f.folder,
           (SELECT group_concat(n.name, '/') FROM former_names n
            WHERE n.file_id = f.id AND n.name_key <> f.name_key),
           s.name, s.kind,
           EXISTS (SELECT 1 FROM versions v JOIN unread_versions u ON u.version_id = v.id
            WHERE v.file_id = f.id
                AND v.number = (SELECT max(number) FROM versions WHERE file_id = f.id)),
           (SELECT checksum FROM versions WHERE file_id = f.id ORDER BY number DESC LIMIT 1)
    FROM files f JOIN states s ON s.key = f.state
    LEFT JOIN checkouts c ON c.file_id = f.id";

/// A renamed user's keys show the new name.
const KEYS: &str = "
    SELECT coalesce(u.username, k.user), k.computer, k.can_write, k.created_at, k.signed_in,
        k.user_id, k.used,
        k.last_used IS NULL OR k.last_used < strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-60 seconds')
    FROM keys k LEFT JOIN users u ON u.id = k.user_id";

impl Tx<'_> {
    /// Whose key the work is for. `None` for a key made by hand and for the command line, whose
    /// rows of history have only the name.
    pub fn acting(&self) -> Option<i64> {
        self.1
    }

    /// Finds a file by its name key, deleted or not, returning its row ID.
    pub fn file(&self, key: &str) -> Result<Option<(i64, FileInfo)>> {
        let workflow = self.workflow()?;
        Ok(self
            .0
            .query_row(&format!("{FILES} WHERE f.name_key = ?1"), [key], |row| {
                Ok((row.get(7)?, file_info(row, &workflow)?))
            })
            .optional()?)
    }

    pub fn insert_file(&self, uid: &str, name: &str, key: &str, state: &str) -> Result<i64> {
        self.0.execute(
            "INSERT INTO files (uid, name, name_key, state) VALUES (?1, ?2, ?3, ?4)",
            [uid, name, key, state],
        )?;
        Ok(self.0.last_insert_rowid())
    }

    /// The present name of the file that used to have this name.
    pub fn renamed(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .0
            .query_row(
                "SELECT f.name FROM former_names n JOIN files f ON f.id = n.file_id
                 WHERE n.name_key = ?1",
                [key],
                |row| row.get(0),
            )
            .optional()?)
    }

    pub fn rename(&self, file: i64, name: &str, key: &str) -> Result<()> {
        // Already there if the file has given up this name before.
        self.0.execute(
            "INSERT INTO former_names (name_key, name, file_id)
             SELECT name_key, name, id FROM files WHERE id = ?1 AND name_key <> ?2
             ON CONFLICT DO NOTHING",
            params![file, key],
        )?;
        self.0.execute(
            "UPDATE files SET name = ?2, name_key = ?3 WHERE id = ?1",
            params![file, name, key],
        )?;
        Ok(())
    }

    pub fn files(&self, deleted: bool) -> Result<Vec<FileInfo>> {
        let mut query = self.0.prepare(&format!(
            "{FILES} WHERE (f.deleted_at IS NOT NULL) = ?1 ORDER BY f.name_key"
        ))?;
        let workflow = self.workflow()?;
        let rows = query.query_map([deleted], |row| file_info(row, &workflow))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Every filled-in card value of each file's latest version, with the file's uid.
    pub fn latest_card_values(&self) -> Result<Vec<(String, String)>> {
        let mut query = self.0.prepare(
            "SELECT f.uid, c.value
             FROM files f JOIN versions v ON v.file_id = f.id
             JOIN card_values c ON c.version_id = v.id
             WHERE v.number = (SELECT max(number) FROM versions WHERE file_id = f.id)",
        )?;
        let rows = query.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Gives a file the next free part number.
    pub fn number_part(&self, file: i64) -> Result<()> {
        self.0.execute(
            "UPDATE files SET part_number =
                 (SELECT coalesce(max(part_number), 0) + 1 FROM files)
             WHERE id = ?1",
            [file],
        )?;
        Ok(())
    }

    pub fn set_state(&self, file: i64, state: &str) -> Result<()> {
        self.0.execute(
            "UPDATE files SET state = ?2 WHERE id = ?1",
            params![file, state],
        )?;
        Ok(())
    }

    pub fn set_folder(&self, file: i64, folder: &str) -> Result<()> {
        self.0.execute(
            "UPDATE files SET folder = ?2 WHERE id = ?1",
            params![file, folder],
        )?;
        self.keep_folder(folder)
    }

    /// Records a folder and those above it. One that is there keeps its spelling.
    pub fn keep_folder(&self, folder: &str) -> Result<()> {
        let ends = folder.match_indices('/').map(|(end, _)| end);
        for end in ends.chain([folder.len()]).filter(|&end| end > 0) {
            let path = &folder[..end];
            self.0.execute(
                "INSERT INTO folders (name_key, path) VALUES (?1, ?2) ON CONFLICT DO NOTHING",
                [&path.to_lowercase(), path],
            )?;
        }
        Ok(())
    }

    /// A folder's path as it is spelt.
    pub fn folder(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .0
            .query_row(
                "SELECT path FROM folders WHERE name_key = ?1",
                [key],
                |row| row.get(0),
            )
            .optional()?)
    }

    pub fn folders(&self) -> Result<Vec<String>> {
        let mut query = self
            .0
            .prepare("SELECT path FROM folders ORDER BY name_key")?;
        let rows = query.query_map([], |row| row.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn delete_folder(&self, key: &str) -> Result<()> {
        self.0
            .execute("DELETE FROM folders WHERE name_key = ?1", [key])?;
        Ok(())
    }

    fn migrate_folders(&self) -> Result<()> {
        let mut query = self
            .0
            .prepare("SELECT DISTINCT folder FROM files WHERE folder <> '' ORDER BY id")?;
        let folders = query.query_map([], |row| row.get::<_, String>(0))?;
        for folder in folders.collect::<rusqlite::Result<Vec<_>>>()? {
            self.keep_folder(&folder)?;
        }
        Ok(())
    }

    pub fn insert_revision(
        &self,
        file: i64,
        revision: u32,
        version: i64,
        actor: &Actor,
    ) -> Result<i64> {
        self.0.execute(
            "INSERT INTO revisions (file_id, revision, version_id, user, computer, user_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                file,
                revision,
                version,
                actor.user,
                actor.computer,
                self.acting()
            ],
        )?;
        Ok(self.0.last_insert_rowid())
    }

    /// Every release of a file, newest first.
    pub fn revisions(&self, file: i64) -> Result<Vec<Revision>> {
        let mut query = self.0.prepare(
            "SELECT r.revision, v.number, r.at, r.user, r.computer
             FROM revisions r JOIN versions v ON v.id = r.version_id
             WHERE r.file_id = ?1 ORDER BY r.id DESC",
        )?;
        let rows = query.query_map([file], |row| {
            Ok(Revision {
                revision: row.get(0)?,
                version: row.get(1)?,
                at: row.get(2)?,
                user: row.get(3)?,
                computer: row.get(4)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn insert_card(&self, version: i64, card: &BTreeMap<String, String>) -> Result<()> {
        for (field, value) in card {
            self.0.execute(
                "INSERT INTO card_values (version_id, field, value) VALUES (?1, ?2, ?3)",
                params![version, field, value],
            )?;
        }
        Ok(())
    }

    pub fn card(&self, version: i64) -> Result<BTreeMap<String, String>> {
        let mut query = self
            .0
            .prepare("SELECT field, value FROM card_values WHERE version_id = ?1")?;
        let rows = query.query_map([version], |row| Ok((row.get(0)?, row.get(1)?)))?;
        let card = rows.collect::<rusqlite::Result<_>>()?;
        // Under the names the variables have now, whatever they were called then.
        Ok(crate::variables::renamed(&self.variable_names()?, card))
    }

    pub fn set_deleted(&self, file: i64, deleted: bool) -> Result<()> {
        self.0.execute(
            "UPDATE files SET deleted_at =
                 CASE WHEN ?2 THEN strftime('%Y-%m-%dT%H:%M:%fZ', 'now') END
             WHERE id = ?1",
            params![file, deleted],
        )?;
        Ok(())
    }

    /// Every file, deleted or not, whose latest version uses any version of this one.
    pub fn current_users(&self, file: i64) -> Result<Vec<FileInfo>> {
        let mut query = self.0.prepare(&format!(
            "{FILES} WHERE f.id IN (
                 SELECT p.file_id
                 FROM versions c
                 JOIN version_references r ON r.child_id = c.id
                 JOIN versions p ON p.id = r.parent_id
                 WHERE c.file_id = ?1
                     AND p.number = (SELECT max(number) FROM versions WHERE file_id = p.file_id))
             ORDER BY f.name_key"
        ))?;
        let workflow = self.workflow()?;
        let rows = query.query_map([file], |row| file_info(row, &workflow))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn insert_version(
        &self,
        file: i64,
        number: u32,
        (checksum, size): (Checksum, u64),
        comment: &str,
        actor: &Actor,
    ) -> Result<i64> {
        self.0.execute(
            "INSERT INTO versions
                 (file_id, number, checksum, size, comment, user, computer, user_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                file,
                number,
                checksum,
                size as i64,
                comment,
                actor.user,
                actor.computer,
                self.acting()
            ],
        )?;
        Ok(self.0.last_insert_rowid())
    }

    /// Records that nobody has read the properties and references of this version.
    pub fn mark_unread(&self, version: i64) -> Result<()> {
        self.0.execute(
            "INSERT INTO unread_versions (version_id) VALUES (?1)",
            [version],
        )?;
        Ok(())
    }

    /// A version made of another one without reading it is as unread as that one.
    pub fn carry_unread(&self, from: i64, to: i64) -> Result<()> {
        self.0.execute(
            "INSERT INTO unread_versions (version_id)
             SELECT ?2 FROM unread_versions WHERE version_id = ?1",
            [from, to],
        )?;
        Ok(())
    }

    pub fn is_unread(&self, version: i64) -> Result<bool> {
        Ok(self.0.query_row(
            "SELECT EXISTS (SELECT 1 FROM unread_versions WHERE version_id = ?1)",
            [version],
            |row| row.get(0),
        )?)
    }

    pub fn insert_written_from(&self, version: i64, from: i64) -> Result<()> {
        self.0.execute(
            "INSERT INTO written_from (version_id, from_version_id) VALUES (?1, ?2)",
            [version, from],
        )?;
        Ok(())
    }

    /// Whether a release was made of what came of writing the approval into this version.
    pub fn released_as_written(&self, file: i64, number: u32) -> Result<bool> {
        Ok(self.0.query_row(
            "SELECT EXISTS (SELECT 1 FROM versions v
                 JOIN written_from w ON w.from_version_id = v.id
                 JOIN revisions r ON r.version_id = w.version_id
                 WHERE v.file_id = ?1 AND v.number = ?2)",
            params![file, number],
            |row| row.get(0),
        )?)
    }

    /// All versions of a file, newest first.
    pub fn versions(&self, file: i64) -> Result<Vec<(i64, Version)>> {
        let mut query = self.0.prepare(&format!(
            "SELECT {VERSION} FROM versions v WHERE v.file_id = ?1 ORDER BY v.number DESC"
        ))?;
        let rows = query.query_map([file], version)?;
        let mut versions = rows.collect::<rusqlite::Result<Vec<_>>>()?;
        for (id, version) in &mut versions {
            version.overwritten = self.overwritten(*id)?;
        }
        Ok(versions)
    }

    /// One version of a file, or the latest if `number` is `None`.
    pub fn version(&self, file: i64, number: Option<u32>) -> Result<Option<(i64, Version)>> {
        let mut found = self
            .0
            .query_row(
                &format!(
                    "SELECT {VERSION} FROM versions v
                     WHERE v.file_id = ?1 AND (?2 IS NULL OR v.number = ?2)
                     ORDER BY v.number DESC LIMIT 1"
                ),
                params![file, number],
                version,
            )
            .optional()?;
        if let Some((id, version)) = &mut found {
            version.overwritten = self.overwritten(*id)?;
        }
        Ok(found)
    }

    pub fn insert_reference(
        &self,
        parent: i64,
        child: i64,
        quantity: u32,
        configuration: &str,
    ) -> Result<()> {
        self.0.execute(
            "INSERT INTO version_references
                 (parent_id, child_id, quantity, child_name, configuration)
             SELECT ?1, v.id, ?3, f.name, ?4 FROM versions v JOIN files f ON f.id = v.file_id
             WHERE v.id = ?2",
            params![parent, child, quantity, configuration],
        )?;
        Ok(())
    }

    /// The version rows that a version was built from, each with the name its content uses for it,
    /// the quantity and the configuration, one row for each configuration.
    pub fn reference_rows(&self, parent: i64) -> Result<Vec<(i64, String, u32, String)>> {
        let mut query = self.0.prepare(
            "SELECT child_id, child_name, quantity, configuration FROM version_references
             WHERE parent_id = ?1 ORDER BY child_name, configuration",
        )?;
        let rows = query.query_map([parent], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// A version by its row, with the row of its file.
    pub fn version_row(&self, id: i64) -> Result<(i64, Version)> {
        Ok(self.0.query_row(
            &format!("SELECT {VERSION}, v.file_id FROM versions v WHERE v.id = ?1"),
            [id],
            |row| Ok((row.get(9)?, version(row)?.1)),
        )?)
    }

    /// What a version was built from, one row for each configuration of each child.
    pub fn configured_references(&self, parent: i64) -> Result<Vec<ConfiguredUse>> {
        let mut query = self.0.prepare(
            "SELECT f.name, v.number, r.quantity, r.configuration
             FROM version_references r
             JOIN versions v ON v.id = r.child_id JOIN files f ON f.id = v.file_id
             WHERE r.parent_id = ?1 ORDER BY f.name_key, r.configuration",
        )?;
        let rows = query.query_map([parent], |row| {
            let configuration: String = row.get(3)?;
            Ok(ConfiguredUse {
                used: UsedVersion {
                    name: row.get(0)?,
                    version: row.get(1)?,
                    quantity: row.get(2)?,
                },
                configuration: Some(configuration).filter(|c| !c.is_empty()),
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// What a version was built from.
    pub fn references(&self, parent: i64) -> Result<Vec<UsedVersion>> {
        self.used(
            "SELECT f.name, v.number, sum(r.quantity)
             FROM version_references r
             JOIN versions v ON v.id = r.child_id JOIN files f ON f.id = v.file_id
             WHERE r.parent_id = ?1 GROUP BY v.id ORDER BY f.name_key",
            parent,
        )
    }

    /// Every assembly or drawing version that used this version.
    pub fn referenced_by(&self, child: i64) -> Result<Vec<UsedVersion>> {
        self.used(
            "SELECT f.name, v.number, sum(r.quantity)
             FROM version_references r
             JOIN versions v ON v.id = r.parent_id JOIN files f ON f.id = v.file_id
             WHERE r.child_id = ?1 GROUP BY v.id ORDER BY f.name_key, v.number",
            child,
        )
    }

    fn used(&self, sql: &str, version: i64) -> Result<Vec<UsedVersion>> {
        let mut query = self.0.prepare(sql)?;
        let rows = query.query_map([version], |row| {
            Ok(UsedVersion {
                name: row.get(0)?,
                version: row.get(1)?,
                quantity: row.get(2)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn checkout(&self, file: i64) -> Result<Option<Checkout>> {
        Ok(self
            .0
            .query_row(
                "SELECT user, computer, at FROM checkouts WHERE file_id = ?1",
                [file],
                |row| {
                    Ok(Checkout {
                        user: row.get(0)?,
                        computer: row.get(1)?,
                        at: row.get(2)?,
                    })
                },
            )
            .optional()?)
    }

    pub fn insert_checkout(&self, file: i64, actor: &Actor) -> Result<()> {
        self.0.execute(
            "INSERT INTO checkouts (file_id, user, computer, user_id) VALUES (?1, ?2, ?3, ?4)",
            params![file, actor.user, actor.computer, self.acting()],
        )?;
        Ok(())
    }

    pub fn delete_checkout(&self, file: i64) -> Result<()> {
        self.0
            .execute("DELETE FROM checkouts WHERE file_id = ?1", [file])?;
        Ok(())
    }

    pub fn insert_log(
        &self,
        actor: &Actor,
        action: &str,
        file: i64,
        version: Option<i64>,
    ) -> Result<()> {
        self.0.execute(
            "INSERT INTO log (user, computer, action, file_id, version_id, user_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                actor.user,
                actor.computer,
                action,
                file,
                version,
                self.acting()
            ],
        )?;
        Ok(())
    }

    /// Logs a change of state, with what things were called at the time.
    #[allow(clippy::too_many_arguments)]
    pub fn insert_log_state(
        &self,
        actor: &Actor,
        action: &str,
        file: i64,
        version: i64,
        [transition, from, to]: [&str; 3],
        comment: Option<&str>,
    ) -> Result<i64> {
        self.0.execute(
            "INSERT INTO log (user, computer, action, file_id, version_id, user_id, transition,
                 from_state, to_state, comment)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                actor.user,
                actor.computer,
                action,
                file,
                version,
                self.acting(),
                transition,
                from,
                to,
                comment
            ],
        )?;
        Ok(self.0.last_insert_rowid())
    }

    /// Logs a rename or a move. `was` is the name or folder that the file had before.
    pub fn insert_log_was(&self, actor: &Actor, action: &str, file: i64, was: &str) -> Result<()> {
        self.0.execute(
            "INSERT INTO log (user, computer, action, file_id, was, user_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![actor.user, actor.computer, action, file, was, self.acting()],
        )?;
        Ok(())
    }

    /// The change log after entry `after`, oldest first.
    /// What happened after an entry, to every file or only this one.
    pub fn log(&self, after: i64, file: Option<i64>) -> Result<Vec<LogEntry>> {
        let mut query = self.0.prepare(
            "SELECT l.seq, l.at, l.user, l.computer, l.action, f.uid, f.name, v.number, l.was,
                 l.transition, l.from_state, l.to_state, l.comment
             FROM log l JOIN files f ON f.id = l.file_id LEFT JOIN versions v ON v.id = l.version_id
             WHERE l.seq > ?1 AND (?2 IS NULL OR l.file_id = ?2) ORDER BY l.seq",
        )?;
        let rows = query.query_map(params![after, file], |row| {
            Ok(LogEntry {
                seq: row.get(0)?,
                at: row.get(1)?,
                user: row.get(2)?,
                computer: row.get(3)?,
                action: row.get(4)?,
                file_uid: row.get(5)?,
                file_name: row.get(6)?,
                version: row.get(7)?,
                was: row.get(8)?,
                transition: row.get(9)?,
                from: row.get(10)?,
                to: row.get(11)?,
                comment: row.get(12)?,
                values: Default::default(),
            })
        })?;
        let mut entries = rows.collect::<rusqlite::Result<Vec<_>>>()?;
        self.fill_log_values(after, file, &mut entries)?;
        Ok(entries)
    }

    pub fn insert_key(&self, hash: &Checksum, actor: &Actor, can_write: bool) -> Result<()> {
        self.0.execute(
            "INSERT INTO keys (key_hash, user, computer, can_write) VALUES (?1, ?2, ?3, ?4)",
            params![hash, actor.user, actor.computer, can_write],
        )?;
        Ok(())
    }

    /// Keys that still work.
    pub fn keys(&self) -> Result<Vec<KeyInfo>> {
        let mut query = self.0.prepare(&format!(
            "{KEYS} WHERE k.revoked_at IS NULL ORDER BY k.computer, k.id"
        ))?;
        let rows = query.query_map([], key_info)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// A working key, whether it has been used before, and whether it is time to note its use.
    pub fn key(&self, hash: &Checksum) -> Result<Option<(KeyInfo, bool, bool)>> {
        Ok(self
            .0
            .query_row(
                &format!("{KEYS} WHERE k.key_hash = ?1 AND k.revoked_at IS NULL"),
                [hash],
                |row| Ok((key_info(row)?, row.get(6)?, row.get(7)?)),
            )
            .optional()?)
    }

    /// To the minute, so that not every request has to write.
    pub fn note_key_use(&self, hash: &Checksum) -> Result<()> {
        self.0.execute(
            "UPDATE keys SET last_used = strftime('%Y-%m-%dT%H:%M:%fZ', 'now') WHERE key_hash = ?1",
            [hash],
        )?;
        Ok(())
    }

    /// Notes the first use of a sign-in key, and revokes the sign-in key it takes over from.
    pub fn use_key(&self, hash: &Checksum, computer: &str) -> Result<()> {
        // Looked at again, because it may have been revoked meanwhile.
        if self.key(hash)?.is_none_or(|(_, used, _)| used) {
            return Ok(());
        }
        self.0.execute(
            "UPDATE keys SET revoked_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
             WHERE computer = ?1 AND revoked_at IS NULL AND signed_in = 1 AND key_hash <> ?2",
            params![computer, hash],
        )?;
        self.0
            .execute("UPDATE keys SET used = 1 WHERE key_hash = ?1", [hash])?;
        Ok(())
    }

    pub fn insert_sign_in_key(
        &self,
        hash: &Checksum,
        actor: &Actor,
        user: i64,
        can_write: bool,
    ) -> Result<()> {
        let by_hand: bool = self.0.query_row(
            "SELECT EXISTS (SELECT 1 FROM keys
             WHERE computer = ?1 AND revoked_at IS NULL AND signed_in = 0)",
            [&actor.computer],
            |row| row.get(0),
        )?;
        if by_hand {
            return Err(Error::HandMadeKey(actor.computer.clone()));
        }
        // An earlier sign-in whose key never arrived.
        self.0.execute(
            "UPDATE keys SET revoked_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
             WHERE computer = ?1 AND revoked_at IS NULL AND used = 0",
            [&actor.computer],
        )?;
        self.0.execute(
            "INSERT INTO keys (key_hash, user, computer, can_write, signed_in, used, user_id)
             VALUES (?1, ?2, ?3, ?4, 1,
                 NOT EXISTS (SELECT 1 FROM keys WHERE computer = ?3 AND revoked_at IS NULL), ?5)",
            params![hash, actor.user, actor.computer, can_write, user],
        )?;
        Ok(())
    }

    /// Returns whether it was a working key made by signing in.
    pub fn revoke_signed_in_key(&self, hash: &Checksum) -> Result<bool> {
        let changed = self.0.execute(
            "UPDATE keys SET revoked_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
             WHERE key_hash = ?1 AND signed_in = 1 AND revoked_at IS NULL",
            [hash],
        )?;
        Ok(changed > 0)
    }

    /// Returns whether there was a working key to revoke.
    pub fn revoke_key(&self, computer: &str) -> Result<bool> {
        let changed = self.0.execute(
            "UPDATE keys SET revoked_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
             WHERE computer = ?1 AND revoked_at IS NULL",
            [computer],
        )?;
        Ok(changed > 0)
    }

    /// The checksum of every stored file the history needs.
    pub fn checksums(&self) -> Result<Vec<Checksum>> {
        // A backup made before there were exports is read as it is.
        let exports: bool = self.0.query_row(
            "SELECT EXISTS (SELECT 1 FROM sqlite_schema WHERE name = 'exports')",
            [],
            |row| row.get(0),
        )?;
        let sql = if exports {
            "SELECT checksum FROM versions UNION SELECT checksum FROM exports ORDER BY 1"
        } else {
            "SELECT DISTINCT checksum FROM versions ORDER BY checksum"
        };
        let mut query = self.0.prepare(sql)?;
        let rows = query.query_map([], |row| row.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

/// The word that an enum is stored as, which is the one it has in JSON.
fn name_of<T: serde::Serialize>(value: &T) -> String {
    match serde_json::to_value(value) {
        Ok(serde_json::Value::String(name)) => name,
        _ => unreachable!("only used for enums without data"),
    }
}

fn from_name<T: serde::de::DeserializeOwned>(name: &str) -> Option<T> {
    serde_json::from_value(name.into()).ok()
}

fn stored<T: serde::de::DeserializeOwned>(row: &Row, column: usize) -> rusqlite::Result<T> {
    from_name(&row.get::<_, String>(column)?).ok_or_else(|| {
        let kind = rusqlite::types::Type::Text;
        rusqlite::Error::FromSqlConversionFailure(column, kind, "not a known word".into())
    })
}

fn key_info(row: &Row) -> rusqlite::Result<KeyInfo> {
    Ok(KeyInfo {
        actor: Actor {
            user: row.get(0)?,
            computer: row.get(1)?,
        },
        can_write: row.get(2)?,
        created_at: row.get(3)?,
        signed_in: row.get(4)?,
        user_id: row.get(5)?,
    })
}

/// Reads a row selected with `FILES`.
fn file_info(row: &Row, workflow: &Workflow) -> rusqlite::Result<FileInfo> {
    let user: Option<String> = row.get(4)?;
    let state_key: String = row.get(8)?;
    let state_kind = stored(row, 14)?;
    let revision = row.get(9)?;
    Ok(FileInfo {
        uid: row.get(0)?,
        name: row.get(1)?,
        latest_version: row.get(2)?,
        deleted: row.get(3)?,
        state: crate::workflow::nearest(workflow, &state_key, state_kind),
        unread: row.get(15)?,
        latest_checksum: row.get(16)?,
        next_revision: Some(crate::workflow::next_revision(
            workflow, &state_key, revision,
        )),
        state_name: row.get(13)?,
        state_kind,
        state_key,
        revision,
        part_number: row
            .get::<_, Option<u32>>(10)?
            .map(|number| format!("P-{number:05}")),
        folder: row.get(11)?,
        // No file name can contain the separator.
        former_names: row
            .get::<_, Option<String>>(12)?
            .map(|names| names.split('/').map(str::to_owned).collect())
            .unwrap_or_default(),
        checkout: match user {
            None => None,
            Some(user) => Some(Checkout {
                user,
                computer: row.get(5)?,
                at: row.get(6)?,
            }),
        },
    })
}

fn version(row: &Row) -> rusqlite::Result<(i64, Version)> {
    Ok((
        row.get(0)?,
        Version {
            number: row.get(1)?,
            checksum: row.get(2)?,
            size: row.get::<_, i64>(3)? as u64,
            comment: row.get(4)?,
            at: row.get(5)?,
            user: row.get(6)?,
            computer: row.get(7)?,
            unread: row.get(8)?,
            overwritten: Vec::new(),
        },
    ))
}

impl ToSql for Checksum {
    fn to_sql(&self, a: Assign) -> rusqlite::Result<()> {
        self.to_string().to_sql(a)
    }
}

impl FromSql for Checksum {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        value.as_str()?.parse().map_err(FromSqlError::other)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// SQLite lets whoever happens to ask at the right moment go first, so with enough others one
    /// that waits can run out of time.
    #[test]
    fn those_who_write_wait_for_each_other_however_long_it_takes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vault.db");
        Db::create(&path).unwrap();
        std::thread::scope(|scope| {
            for _ in 0..10 {
                scope.spawn(|| {
                    let db = Db::open(&path).unwrap();
                    db.connection
                        .busy_timeout(Duration::from_millis(200))
                        .unwrap();
                    db.write(|_| {
                        std::thread::sleep(Duration::from_millis(100));
                        Ok(())
                    })
                    .unwrap();
                });
            }
        });
    }
}

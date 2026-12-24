//! The SQL for users, groups, their keys and the admin log.

use rusqlite::{OptionalExtension, Row, params};

use super::Tx;
use crate::{Actor, AdminEntry, Group, Result, Right, Rights, User};

/// What signing in needs to know about a user.
pub(crate) struct Login {
    pub id: i64,
    pub username: String,
    pub password_hash: String,
    pub enabled: bool,
}

const USER: &str = "id, username, full_name, enabled, last_sign_in, changed, initials";
const NOW: &str = "strftime('%Y-%m-%dT%H:%M:%fZ', 'now')";

impl Tx<'_> {
    pub fn login(&self, username: &str) -> Result<Option<Login>> {
        Ok(self
            .0
            .query_row(
                "SELECT id, username, password_hash, enabled FROM users WHERE name_key = ?1",
                [username.to_lowercase()],
                login,
            )
            .optional()?)
    }

    /// Who used to have this name, and what they are called now.
    pub fn former_username(&self, name: &str) -> Result<Option<(i64, String)>> {
        Ok(self
            .0
            .query_row(
                "SELECT u.id, u.username FROM former_usernames f JOIN users u ON u.id = f.user_id
                 WHERE f.name_key = ?1",
                [name.to_lowercase()],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?)
    }

    pub fn keep_former_username(&self, user: i64, name: &str) -> Result<()> {
        self.0.execute(
            "INSERT INTO former_usernames (name_key, name, user_id) VALUES (?1, ?2, ?3)
             ON CONFLICT DO NOTHING",
            params![name.to_lowercase(), name, user],
        )?;
        Ok(())
    }

    pub fn login_by_id(&self, id: i64) -> Result<Option<Login>> {
        Ok(self
            .0
            .query_row(
                "SELECT id, username, password_hash, enabled FROM users WHERE id = ?1",
                [id],
                login,
            )
            .optional()?)
    }

    pub fn user(&self, id: i64) -> Result<Option<User>> {
        let found = self
            .0
            .query_row(
                &format!("SELECT {USER} FROM users WHERE id = ?1"),
                [id],
                user,
            )
            .optional()?;
        found.map(|user| self.with_groups(user)).transpose()
    }

    pub fn users(&self) -> Result<Vec<User>> {
        let mut query = self
            .0
            .prepare(&format!("SELECT {USER} FROM users ORDER BY name_key"))?;
        let users = query
            .query_map([], user)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        users.into_iter().map(|u| self.with_groups(u)).collect()
    }

    fn with_groups(&self, mut user: User) -> Result<User> {
        user.groups = self.ids(
            "SELECT group_id FROM user_groups WHERE user_id = ?1 ORDER BY group_id",
            user.id,
        )?;
        Ok(user)
    }

    fn ids(&self, sql: &str, id: i64) -> Result<Vec<i64>> {
        let mut query = self.0.prepare(sql)?;
        let rows = query.query_map([id], |row| row.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn insert_user(&self, username: &str, full_name: &str, password_hash: &str) -> Result<i64> {
        self.0.execute(
            "INSERT INTO users (username, name_key, full_name, password_hash)
             VALUES (?1, ?2, ?3, ?4)",
            params![username, username.to_lowercase(), full_name, password_hash],
        )?;
        Ok(self.0.last_insert_rowid())
    }

    pub fn update_user(
        &self,
        id: i64,
        username: &str,
        full_name: &str,
        enabled: bool,
    ) -> Result<()> {
        self.0.execute(
            "UPDATE users SET username = ?2, name_key = ?3, full_name = ?4, enabled = ?5 WHERE id = ?1",
            params![id, username, username.to_lowercase(), full_name, enabled],
        )?;
        Ok(())
    }

    pub fn set_initials(&self, id: i64, initials: &str) -> Result<()> {
        self.0.execute(
            "UPDATE users SET initials = ?2 WHERE id = ?1",
            params![id, initials],
        )?;
        Ok(())
    }

    /// A check-out is a lock and not history, so it follows its user's new name.
    pub fn rename_check_outs(&self, old: &str, new: &str) -> Result<()> {
        self.0
            .execute("UPDATE checkouts SET user = ?2 WHERE user = ?1", [old, new])?;
        Ok(())
    }

    pub fn touch_user(&self, id: i64) -> Result<()> {
        self.0
            .execute("UPDATE users SET changed = changed + 1 WHERE id = ?1", [id])?;
        Ok(())
    }

    pub fn set_password_hash(&self, id: i64, hash: &str) -> Result<()> {
        self.0.execute(
            "UPDATE users SET password_hash = ?2 WHERE id = ?1",
            params![id, hash],
        )?;
        Ok(())
    }

    pub fn signed_in_now(&self, id: i64) -> Result<()> {
        self.0.execute(
            &format!("UPDATE users SET last_sign_in = {NOW} WHERE id = ?1"),
            [id],
        )?;
        Ok(())
    }

    pub fn set_membership(&self, user: i64, group: i64, member: bool) -> Result<()> {
        let sql = if member {
            "INSERT INTO user_groups (user_id, group_id) VALUES (?1, ?2) ON CONFLICT DO NOTHING"
        } else {
            "DELETE FROM user_groups WHERE user_id = ?1 AND group_id = ?2"
        };
        self.0.execute(sql, [user, group])?;
        Ok(())
    }

    /// The groups, with the ID of the built-in group of administrators first.
    pub fn groups(&self) -> Result<Vec<Group>> {
        let mut query = self
            .0
            .prepare("SELECT id, name, built_in IS NOT NULL, changed FROM groups ORDER BY id")?;
        let groups = query
            .query_map([], |row| {
                Ok(Group {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    rights: Vec::new(),
                    built_in: row.get(2)?,
                    members: Vec::new(),
                    changed: row.get(3)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        groups
            .into_iter()
            .map(|mut group| {
                group.rights = self
                    .rights(
                        "SELECT allows FROM group_rights WHERE group_id = ?1",
                        group.id,
                    )?
                    .into_iter()
                    .collect();
                group.members = self.ids(
                    "SELECT user_id FROM user_groups WHERE group_id = ?1 ORDER BY user_id",
                    group.id,
                )?;
                Ok(group)
            })
            .collect()
    }

    fn rights(&self, sql: &str, id: i64) -> Result<Rights> {
        let mut query = self.0.prepare(sql)?;
        let rows = query.query_map([id], |row| row.get::<_, String>(0))?;
        let names = rows.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(Right::ALL
            .into_iter()
            .filter(|right| names.iter().any(|name| name == right.id()))
            .collect())
    }

    /// The rights of all of an enabled user's groups together.
    pub fn user_rights(&self, user: i64) -> Result<Rights> {
        self.rights(
            "SELECT DISTINCT r.allows FROM users u
             JOIN user_groups m ON m.user_id = u.id JOIN group_rights r ON r.group_id = m.group_id
             WHERE u.id = ?1 AND u.enabled = 1",
            user,
        )
    }

    /// Enabled users with the right to administer. Each has a password.
    pub fn administrators(&self) -> Result<u32> {
        Ok(self.0.query_row(
            "SELECT count(DISTINCT u.id) FROM users u
             JOIN user_groups m ON m.user_id = u.id JOIN group_rights r ON r.group_id = m.group_id
             WHERE u.enabled = 1 AND r.allows = 'admin'",
            [],
            |row| row.get(0),
        )?)
    }

    /// The ID of the built-in group of administrators.
    pub fn administrators_group(&self) -> Result<i64> {
        Ok(self.0.query_row(
            "SELECT id FROM groups WHERE built_in = 'admins'",
            [],
            |row| row.get(0),
        )?)
    }

    pub fn insert_group(&self, name: &str) -> Result<i64> {
        self.0.execute(
            "INSERT INTO groups (name, name_key) VALUES (?1, ?2)",
            [name, &name.to_lowercase()],
        )?;
        Ok(self.0.last_insert_rowid())
    }

    pub fn group_id(&self, name: &str) -> Result<Option<i64>> {
        Ok(self
            .0
            .query_row(
                "SELECT id FROM groups WHERE name_key = ?1",
                [name.to_lowercase()],
                |row| row.get(0),
            )
            .optional()?)
    }

    pub fn rename_group(&self, id: i64, name: &str) -> Result<()> {
        self.0.execute(
            "UPDATE groups SET name = ?2, name_key = ?3 WHERE id = ?1",
            params![id, name, name.to_lowercase()],
        )?;
        Ok(())
    }

    pub fn touch_group(&self, id: i64) -> Result<()> {
        self.0.execute(
            "UPDATE groups SET changed = changed + 1 WHERE id = ?1",
            [id],
        )?;
        Ok(())
    }

    pub fn set_group_rights(&self, group: i64, rights: &Rights) -> Result<()> {
        self.0
            .execute("DELETE FROM group_rights WHERE group_id = ?1", [group])?;
        for right in rights {
            self.0.execute(
                "INSERT INTO group_rights (group_id, allows) VALUES (?1, ?2)",
                params![group, right.id()],
            )?;
        }
        Ok(())
    }

    pub fn delete_group(&self, id: i64) -> Result<()> {
        // Only retired transitions can still name it.
        self.0
            .execute("DELETE FROM transition_groups WHERE group_id = ?1", [id])?;
        self.0
            .execute("DELETE FROM group_rights WHERE group_id = ?1", [id])?;
        self.0.execute("DELETE FROM groups WHERE id = ?1", [id])?;
        Ok(())
    }

    /// Ends a user's sign-ins, on one computer or all, apart from the key with the hash `keep`.
    /// Returns how many there were.
    pub fn revoke_sign_ins(
        &self,
        user: i64,
        computer: Option<&str>,
        keep: Option<&str>,
    ) -> Result<usize> {
        Ok(self.0.execute(
            &format!(
                "UPDATE keys SET revoked_at = {NOW}
                 WHERE user_id = ?1 AND signed_in = 1 AND revoked_at IS NULL
                     AND (?2 IS NULL OR computer = ?2) AND (?3 IS NULL OR key_hash <> ?3)"
            ),
            params![user, computer, keep],
        )?)
    }

    /// The computers a user is signed in on, with when they signed in and last used the key.
    pub fn sign_ins(&self, user: i64) -> Result<Vec<(String, String, Option<String>)>> {
        let mut query = self.0.prepare(
            "SELECT computer, max(created_at), max(last_used) FROM keys
             WHERE user_id = ?1 AND revoked_at IS NULL AND signed_in = 1
             GROUP BY computer ORDER BY computer",
        )?;
        let rows = query.query_map([user], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn insert_admin_log(&self, actor: &Actor, what: &str) -> Result<()> {
        self.0.execute(
            "INSERT INTO admin_log (user, computer, what, user_id) VALUES (?1, ?2, ?3, ?4)",
            params![actor.user, actor.computer, what, self.acting()],
        )?;
        Ok(())
    }

    /// The newest entries first: at most `limit`, all older than the entry `before`.
    pub fn admin_log(&self, before: Option<i64>, limit: u32) -> Result<Vec<AdminEntry>> {
        let mut query = self.0.prepare(
            "SELECT seq, at, user, computer, what FROM admin_log
             WHERE ?1 IS NULL OR seq < ?1 ORDER BY seq DESC LIMIT ?2",
        )?;
        let rows = query.query_map(params![before, limit], |row| {
            Ok(AdminEntry {
                id: row.get(0)?,
                at: row.get(1)?,
                user: row.get(2)?,
                computer: row.get(3)?,
                what: row.get(4)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Moves the one owner of schema 6 into the new tables, as the first administrator, and hands
    /// them the keys that signing in made.
    pub fn migrate_owner(&self) -> Result<()> {
        let owner: Option<(String, String)> = self
            .0
            .query_row("SELECT username, password_hash FROM owner", [], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .optional()?;
        if let Some((username, password_hash)) = owner {
            let id = self.insert_user(&username, "", &password_hash)?;
            self.set_membership(id, self.administrators_group()?, true)?;
            self.0
                .execute("UPDATE keys SET user_id = ?1 WHERE signed_in = 1", [id])?;
        }
        self.0.execute_batch("DROP TABLE owner")?;
        Ok(())
    }
}

fn login(row: &Row) -> rusqlite::Result<Login> {
    Ok(Login {
        id: row.get(0)?,
        username: row.get(1)?,
        password_hash: row.get(2)?,
        enabled: row.get(3)?,
    })
}

fn user(row: &Row) -> rusqlite::Result<User> {
    Ok(User {
        id: row.get(0)?,
        username: row.get(1)?,
        full_name: row.get(2)?,
        enabled: row.get(3)?,
        groups: Vec::new(),
        last_sign_in: row.get(4)?,
        changed: row.get(5)?,
        initials: row.get(6)?,
    })
}

//! The SQL for states and transitions.

use rusqlite::params;

use super::Tx;
use crate::{Result, Transition, Workflow, WorkflowState};

impl Tx<'_> {
    /// The whole workflow, retired parts too, in the order to show.
    pub fn workflow(&self) -> Result<Workflow> {
        let changed = self
            .0
            .query_row("SELECT changed FROM workflow", [], |row| row.get(0))?;
        let mut query = self.0.prepare(
            "SELECT id, key, name, kind, position, retired FROM states ORDER BY position, id",
        )?;
        let states = query
            .query_map([], |row| {
                Ok(WorkflowState {
                    id: row.get(0)?,
                    key: row.get(1)?,
                    name: row.get(2)?,
                    kind: super::stored(row, 3)?,
                    order: row.get(4)?,
                    retired: row.get(5)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        let mut query = self.0.prepare(
            "SELECT id, key, name, from_state, to_state, effect, position, retired, asks,
                 comment_required, not_by_checker, actions
             FROM transitions ORDER BY position, id",
        )?;
        let mut transitions = query
            .query_map([], |row| {
                Ok(Transition {
                    id: row.get(0)?,
                    key: row.get(1)?,
                    name: row.get(2)?,
                    from: row.get(3)?,
                    to: row.get(4)?,
                    effect: super::stored(row, 5)?,
                    groups: Vec::new(),
                    asks: listed(row, 8)?,
                    comment_required: row.get(9)?,
                    not_by_checker: row.get(10)?,
                    actions: listed(row, 11)?,
                    order: row.get(6)?,
                    retired: row.get(7)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut query = self.0.prepare(
            "SELECT group_id FROM transition_groups WHERE transition_id = ?1 ORDER BY group_id",
        )?;
        for transition in &mut transitions {
            let groups = query.query_map([transition.id], |row| row.get(0))?;
            transition.groups = groups.collect::<rusqlite::Result<_>>()?;
        }
        // What is asked is stored by ID, and told by the variable's name of now.
        let mut name = self.0.prepare("SELECT name FROM variables WHERE id = ?1")?;
        for ask in transitions.iter_mut().flat_map(|t| &mut t.asks) {
            ask.variable = name.query_row([ask.variable_id], |row| row.get(0))?;
        }
        Ok(Workflow {
            changed,
            states,
            transitions,
        })
    }

    /// The highest ID that a table has ever handed out.
    pub fn last_id(&self, table: &str) -> Result<i64> {
        Ok(self.0.query_row(
            "SELECT coalesce(max(seq), 0) FROM sqlite_sequence WHERE name = ?1",
            [table],
            |row| row.get(0),
        )?)
    }

    /// Stores a checked workflow. Nothing is ever removed, so every ID stays what it was.
    pub fn write_workflow(&self, workflow: &Workflow) -> Result<()> {
        self.0
            .execute("UPDATE workflow SET changed = ?1", [workflow.changed])?;
        // Out of the way first, so that two states can swap names.
        self.0
            .execute("UPDATE states SET name_key = '\n' || id", [])?;
        for state in &workflow.states {
            self.0.execute(
                "INSERT INTO states (id, key, name, name_key, kind, position, retired)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                 ON CONFLICT (id) DO UPDATE SET name = ?3, name_key = ?4, kind = ?5,
                     position = ?6, retired = ?7",
                params![
                    state.id,
                    state.key,
                    state.name,
                    state.name.to_lowercase(),
                    super::name_of(&state.kind),
                    state.order,
                    state.retired,
                ],
            )?;
        }
        self.0.execute("DELETE FROM transition_groups", [])?;
        for t in &workflow.transitions {
            self.0.execute(
                "INSERT INTO transitions
                     (id, key, name, from_state, to_state, effect, position, retired, asks,
                      comment_required, not_by_checker, actions)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
                 ON CONFLICT (id) DO UPDATE SET name = ?3, from_state = ?4, to_state = ?5,
                     effect = ?6, position = ?7, retired = ?8, asks = ?9,
                     comment_required = ?10, not_by_checker = ?11, actions = ?12",
                params![
                    t.id,
                    t.key,
                    t.name,
                    t.from,
                    t.to,
                    super::name_of(&t.effect),
                    t.order,
                    t.retired,
                    serde_json::to_string(&t.asks).unwrap_or_else(|_| "[]".into()),
                    t.comment_required,
                    t.not_by_checker,
                    serde_json::to_string(&t.actions).unwrap_or_else(|_| "[]".into()),
                ],
            )?;
            for group in &t.groups {
                self.0.execute(
                    "INSERT INTO transition_groups (transition_id, group_id) VALUES (?1, ?2)",
                    [t.id, *group],
                )?;
            }
        }
        Ok(())
    }

    /// Files in a state, deleted ones too.
    pub fn files_in_state(&self, key: &str) -> Result<u32> {
        Ok(self.0.query_row(
            "SELECT count(*) FROM files WHERE state = ?1",
            [key],
            |row| row.get(0),
        )?)
    }

    /// Whether a transition in use names this group.
    pub fn group_in_workflow(&self, group: i64) -> Result<bool> {
        Ok(self.0.query_row(
            "SELECT EXISTS (SELECT 1 FROM transition_groups g JOIN transitions t
                 ON t.id = g.transition_id WHERE g.group_id = ?1 AND t.retired = 0)",
            [group],
            |row| row.get(0),
        )?)
    }
}

/// What a transition asks for or does. One that can't be read is an error: taken for none, a file
/// could be approved without the initials that are asked for.
fn listed<T: serde::de::DeserializeOwned>(row: &rusqlite::Row, at: usize) -> rusqlite::Result<T> {
    serde_json::from_str(&row.get::<_, String>(at)?).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(at, rusqlite::types::Type::Text, e.into())
    })
}

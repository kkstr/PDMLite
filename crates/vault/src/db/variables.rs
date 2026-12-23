//! The SQL for variables.

use std::collections::HashMap;

use rusqlite::params;

use super::Tx;
use crate::{Result, Variable};

impl Tx<'_> {
    /// Every variable, retired ones too, in the order to show.
    pub fn variables(&self) -> Result<Vec<Variable>> {
        let mut query = self.0.prepare(
            "SELECT id, name, kind, unit, choices, applies_to, required, property, source,
                 built_in, retired, changed, worked_out, round
             FROM variables ORDER BY position, id",
        )?;
        let rows = query.query_map([], |row| {
            let properties: Vec<String> =
                serde_json::from_str(&row.get::<_, String>(7)?).unwrap_or_default();
            let worked_out: String = row.get(12)?;
            let round: String = row.get(13)?;
            Ok(Variable {
                id: row.get(0)?,
                name: row.get(1)?,
                kind: super::stored(row, 2)?,
                unit: row.get(3)?,
                values: serde_json::from_str(&row.get::<_, String>(4)?).unwrap_or_default(),
                applies_to: row
                    .get::<_, String>(5)?
                    .split(',')
                    .filter_map(super::from_name)
                    .collect(),
                required_for_release: row.get(6)?,
                property: properties.first().cloned().unwrap_or_default(),
                properties,
                worked_out: super::from_name(&worked_out),
                source: super::stored(row, 8)?,
                built_in: row.get(9)?,
                set_by_transition: !round.is_empty(),
                round,
                retired: row.get(10)?,
                changed: row.get(11)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The present name of the variable that each name, past or present, stands for. It is empty
    /// for one that the vault works out, whose value is never taken from anyone, and marked for one
    /// that only a change of state sets.
    pub fn variable_names(&self) -> Result<HashMap<String, String>> {
        let mut query = self.0.prepare(
            "SELECT n.name_key,
                 CASE WHEN v.round <> '' THEN char(1) || v.name
                      WHEN v.worked_out <> '' THEN '' ELSE v.name END
             FROM variable_names n JOIN variables v ON v.id = n.variable_id",
        )?;
        let rows = query.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The variable that a name stands or stood for.
    pub fn variable_named(&self, name: &str) -> Result<Option<i64>> {
        let mut query = self
            .0
            .prepare("SELECT variable_id FROM variable_names WHERE name_key = ?1")?;
        let mut rows = query.query([name.to_lowercase()])?;
        Ok(rows.next()?.map(|row| row.get(0)).transpose()?)
    }

    /// Makes a variable at the end of the list. `variable.id` is not used.
    pub fn insert_variable(&self, variable: &Variable) -> Result<i64> {
        self.0.execute(
            "INSERT INTO variables (name, kind, property, position)
             VALUES (?1, '', '', (SELECT coalesce(max(position), 0) + 1 FROM variables))",
            [&variable.name],
        )?;
        let id = self.0.last_insert_rowid();
        self.write_variable(id, variable)?;
        Ok(id)
    }

    /// Stores everything about a variable, and remembers its name.
    pub fn write_variable(&self, id: i64, variable: &Variable) -> Result<()> {
        let applies: Vec<String> = variable.applies_to.iter().map(super::name_of).collect();
        self.0.execute(
            "UPDATE variables SET name = ?2, kind = ?3, unit = ?4, choices = ?5, applies_to = ?6,
                 required = ?7, property = ?8, source = ?9, retired = ?10, changed = ?11
             WHERE id = ?1",
            params![
                id,
                variable.name,
                super::name_of(&variable.kind),
                variable.unit,
                serde_json::Value::from(variable.values.clone()).to_string(),
                applies.join(","),
                variable.required_for_release,
                serde_json::Value::from(variable.properties.clone()).to_string(),
                super::name_of(&variable.source),
                variable.retired,
                variable.changed,
            ],
        )?;
        self.0.execute(
            "INSERT INTO variable_names (name_key, variable_id) VALUES (?1, ?2)
             ON CONFLICT DO NOTHING",
            params![variable.name.to_lowercase(), id],
        )?;
        Ok(())
    }

    pub fn set_variable_position(&self, id: i64, position: usize) -> Result<()> {
        self.0.execute(
            "UPDATE variables SET position = ?2 WHERE id = ?1",
            params![id, position as i64],
        )?;
        Ok(())
    }
}

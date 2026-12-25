//! What schema 12 brings that SQL alone can't, and the SQL for the values that changes of state
//! set.

use std::collections::BTreeMap;

use rusqlite::{OptionalExtension, params};

use super::Tx;
use crate::{
    Ask, Effect, LogEntry, Prefill, Result, StateKind, Transition, Workflow, WorkflowState,
};

/// A built-in variable as it is from schema 12 on.
struct Built {
    name: &'static str,
    kind: &'static str,
    unit: &'static str,
    applies_to: &'static str,
    properties: &'static [&'static str],
    source: &'static str,
    worked_out: &'static str,
    round: &'static str,
}

const ALL_FILES: &str = "part,assembly,drawing,other";
/// Not drawings, which show what their model has.
const NOT_DRAWINGS: &str = "part,assembly,other";

const fn text(name: &'static str, properties: &'static [&'static str]) -> Built {
    Built {
        name,
        kind: "text",
        unit: "",
        applies_to: ALL_FILES,
        properties,
        source: "property",
        worked_out: "",
        round: "",
    }
}

/// In the order to show. `CARD_FIELDS` has the same names.
fn built_ins() -> [Built; 19] {
    let not_drawings = |name, properties| Built {
        applies_to: NOT_DRAWINGS,
        ..text(name, properties)
    };
    let date = |name, properties| Built {
        kind: "date",
        ..text(name, properties)
    };
    let round = |step, built| Built {
        round: step,
        ..built
    };
    [
        text("Document Number", &["Document Number"]),
        text("CAD Number", &["CadNum", "CAD Number"]),
        text("Part Name", &["PartName", "Part Name"]),
        text("Description", &["Description"]),
        text("R&D Number", &["Number", "R&D Number"]),
        text("Drawn By", &["DrawnBy", "Drawn By"]),
        date("Date Drawn", &["DateOfDrawing", "Date Drawn"]),
        round("checked", text("Checked By", &["CheckedBy", "Checked By"])),
        round(
            "checked",
            date("Checked Date", &["CheckedDate", "Checked Date"]),
        ),
        round(
            "approved",
            text("Approved By", &["ApprovedBy", "Approved By"]),
        ),
        round(
            "approved",
            date("Approved Date", &["ApprovedDate", "Approved Date"]),
        ),
        text("Project Name", &["Project Name"]),
        text("Project Number", &["Project Number"]),
        not_drawings("Material", &["Material"]),
        not_drawings("Heat Treatment", &["HeatTreatment", "Heat Treatment"]),
        not_drawings(
            "Surface Treatment",
            &["SurfaceTreatment", "Surface Treatment"],
        ),
        Built {
            kind: "number",
            unit: "kg",
            applies_to: "part,assembly",
            source: "mass",
            ..text("Weight", &["Weight"])
        },
        Built {
            worked_out: "state",
            ..text("Watermark", &["Watermark"])
        },
        Built {
            worked_out: "folder",
            ..text("Project Path", &["ProjectPath", "Project Path"])
        },
    ]
}

impl Tx<'_> {
    pub fn migrate_fields(&self) -> Result<()> {
        self.add_fields()?;
        self.add_checking()?;
        self.keep_checkers()
    }

    /// Adds the new built-in variables, gives the old ones their properties and puts all in order.
    /// A variable that an administrator already made under one of the names stays theirs, except
    /// that one which only a change of state may set becomes such a one.
    fn add_fields(&self) -> Result<()> {
        // The administrator's own follow the built-in ones.
        self.0.execute(
            "UPDATE variables SET position = position + 100 WHERE built_in = 0",
            [],
        )?;
        for (position, built) in (1..).zip(built_ins()) {
            let properties = serde_json::Value::from(built.properties.to_vec()).to_string();
            let found: Option<(i64, bool)> = self
                .0
                .query_row(
                    "SELECT v.id, v.built_in FROM variable_names n
                     JOIN variables v ON v.id = n.variable_id WHERE n.name_key = ?1",
                    [built.name.to_lowercase()],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?;
            match found {
                None => {
                    self.0.execute(
                        "INSERT INTO variables (name, kind, unit, applies_to, property, source,
                             worked_out, round, built_in, position)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 1, ?9)",
                        params![
                            built.name,
                            built.kind,
                            built.unit,
                            built.applies_to,
                            properties,
                            built.source,
                            built.worked_out,
                            built.round,
                            position
                        ],
                    )?;
                    self.0.execute(
                        "INSERT INTO variable_names (name_key, variable_id) VALUES (?1, ?2)",
                        params![built.name.to_lowercase(), self.0.last_insert_rowid()],
                    )?;
                }
                // One of the first ten. Nothing but the schema has set these yet.
                Some((id, true)) => {
                    self.0.execute(
                        "UPDATE variables SET applies_to = ?2, property = ?3, position = ?4
                         WHERE id = ?1",
                        params![id, built.applies_to, properties, position],
                    )?;
                }
                Some((id, false)) if !built.round.is_empty() => {
                    self.0.execute(
                        "UPDATE variables SET round = ?2, built_in = 1, retired = 0, required = 0,
                             position = ?3 WHERE id = ?1",
                        params![id, built.round, position],
                    )?;
                }
                Some(_) => {}
            }
        }
        Ok(())
    }

    /// Puts the Checked and Approved steps between In Work and Released, if the workflow is still
    /// the one a vault starts with. No file changes its state.
    fn add_checking(&self) -> Result<()> {
        let mut workflow = self.workflow()?;
        if !is_first_workflow(&workflow) {
            return Ok(());
        }
        let id = |name: &str| -> Result<i64> {
            Ok(self.0.query_row(
                "SELECT variable_id FROM variable_names WHERE name_key = ?1",
                [name.to_lowercase()],
                |row| row.get(0),
            )?)
        };
        let ask = |variable: &str, label: &str, prefill| -> Result<Ask> {
            Ok(Ask {
                variable_id: id(variable)?,
                variable: variable.to_owned(),
                label: label.to_owned(),
                required: true,
                prefill,
            })
        };
        let asks = |step: &str| -> Result<Vec<Ask>> {
            Ok(vec![
                ask(
                    &format!("{step} By"),
                    &format!("{step} by"),
                    Prefill::Initials,
                )?,
                ask(
                    &format!("{step} Date"),
                    &format!("{step} on"),
                    Prefill::Today,
                )?,
            ])
        };
        let locked = |id, key: &str, name: &str| WorkflowState {
            id,
            key: key.to_owned(),
            name: name.to_owned(),
            kind: StateKind::Locked,
            order: 0,
            retired: false,
        };
        let (checked, approved) = (5, 6);
        workflow
            .states
            .insert(1, locked(checked, "checked", "Checked"));
        workflow
            .states
            .insert(2, locked(approved, "approved", "Approved"));
        let step = |id, key: &str, name: &str, from, to, asks| Transition {
            id,
            key: key.to_owned(),
            name: name.to_owned(),
            from,
            to,
            effect: Effect::None,
            groups: Vec::new(),
            asks,
            comment_required: false,
            not_by_checker: false,
            actions: Vec::new(),
            order: 0,
            retired: false,
        };
        let back = |id, key: &str, from| Transition {
            comment_required: true,
            ..step(id, key, "Send back", from, 1, Vec::new())
        };
        // Release keeps its ID and key, and goes from Approved now.
        workflow.transitions[0].from = approved;
        workflow.transitions[3].asks = asks("Checked")?;
        let check = step(7, "check", "Check", 1, checked, asks("Checked")?);
        let approve = step(
            8,
            "approve",
            "Approve",
            checked,
            approved,
            asks("Approved")?,
        );
        workflow.transitions.insert(0, check);
        workflow.transitions.insert(1, approve);
        workflow
            .transitions
            .insert(3, back(9, "check-back", checked));
        workflow
            .transitions
            .insert(4, back(10, "approve-back", approved));
        for (order, state) in (1..).zip(&mut workflow.states) {
            state.order = order;
        }
        for (order, transition) in (1..).zip(&mut workflow.transitions) {
            transition.order = order;
        }
        self.write_workflow(&workflow)
    }

    /// Releases made until now showed who released as "Checked By". That stays on their cards.
    fn keep_checkers(&self) -> Result<()> {
        self.0.execute_batch(
            "INSERT INTO revision_values (revision_id, variable_id, value)
                 SELECT r.id, v.id, CASE v.name WHEN 'Checked By' THEN r.user
                     ELSE substr(r.at, 1, 10) END
                 FROM revisions r JOIN variables v ON v.round = 'checked'
                 WHERE v.name IN ('Checked By', 'Checked Date');
             -- A minor edit has yet to be checked.
             INSERT INTO file_values (file_id, variable_id, value)
                 SELECT r.file_id, x.variable_id, x.value FROM revision_values x
                 JOIN revisions r ON r.id = x.revision_id JOIN files f ON f.id = r.file_id
                 WHERE f.state IN ('released', 'obsolete')
                     AND r.id = (SELECT max(id) FROM revisions WHERE file_id = r.file_id);",
        )?;
        Ok(())
    }

    /// The day it is here, as YYYY-MM-DD.
    pub fn today(&self) -> Result<String> {
        Ok(self
            .0
            .query_row("SELECT date('now', 'localtime')", [], |row| row.get(0))?)
    }

    /// Whether this is a calendar day that has begun somewhere on earth.
    pub fn is_past_date(&self, date: &str) -> Result<bool> {
        Ok(self.0.query_row(
            "SELECT coalesce(date(?1) = ?1 AND ?1 <= date('now', '+14 hours'), 0)",
            [date],
            |row| row.get(0),
        )?)
    }

    /// The values of the round a file is in, by variable.
    pub fn file_values(&self, file: i64) -> Result<BTreeMap<String, String>> {
        self.values(
            "SELECT v.name, x.value FROM file_values x JOIN variables v ON v.id = x.variable_id
             WHERE x.file_id = ?1",
            file,
        )
    }

    /// The values as they were when this version was last released. `None` if it never was.
    pub fn released_values(
        &self,
        file: i64,
        version: i64,
    ) -> Result<Option<BTreeMap<String, String>>> {
        let revision: Option<i64> = self.0.query_row(
            "SELECT max(id) FROM revisions WHERE file_id = ?1 AND version_id = ?2",
            [file, version],
            |row| row.get(0),
        )?;
        let Some(revision) = revision else {
            return Ok(None);
        };
        self.values(
            "SELECT v.name, x.value FROM revision_values x
             JOIN variables v ON v.id = x.variable_id WHERE x.revision_id = ?1",
            revision,
        )
        .map(Some)
    }

    fn values(&self, sql: &str, id: i64) -> Result<BTreeMap<String, String>> {
        let mut query = self.0.prepare(sql)?;
        let rows = query.query_map([id], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Sets a value of the round, or with an empty one clears it.
    pub fn set_file_value(&self, file: i64, variable: i64, value: &str) -> Result<()> {
        if value.is_empty() {
            self.0.execute(
                "DELETE FROM file_values WHERE file_id = ?1 AND variable_id = ?2",
                [file, variable],
            )?;
        } else {
            self.0.execute(
                "INSERT INTO file_values (file_id, variable_id, value) VALUES (?1, ?2, ?3)
                 ON CONFLICT DO UPDATE SET value = ?3",
                params![file, variable, value],
            )?;
        }
        Ok(())
    }

    pub fn insert_log_value(&self, log: i64, variable: i64, value: &str) -> Result<()> {
        self.0.execute(
            "INSERT INTO log_values (log_seq, variable_id, value) VALUES (?1, ?2, ?3)",
            params![log, variable, value],
        )?;
        Ok(())
    }

    /// Puts into these entries what each change set.
    pub fn fill_log_values(
        &self,
        after: i64,
        file: Option<i64>,
        entries: &mut [LogEntry],
    ) -> Result<()> {
        let mut query = self.0.prepare(
            "SELECT x.log_seq, v.name, x.value FROM log_values x
             JOIN variables v ON v.id = x.variable_id JOIN log l ON l.seq = x.log_seq
             WHERE x.log_seq > ?1 AND (?2 IS NULL OR l.file_id = ?2)",
        )?;
        let mut rows = query.query(params![after, file])?;
        while let Some(row) = rows.next()? {
            let seq: i64 = row.get(0)?;
            if let Ok(at) = entries.binary_search_by_key(&seq, |entry| entry.seq) {
                entries[at].values.insert(row.get(1)?, row.get(2)?);
            }
        }
        Ok(())
    }

    /// Keeps the values of the round with a release.
    pub fn keep_values(&self, revision: i64, file: i64) -> Result<()> {
        self.0.execute(
            "INSERT INTO revision_values (revision_id, variable_id, value)
             SELECT ?1, variable_id, value FROM file_values WHERE file_id = ?2",
            [revision, file],
        )?;
        Ok(())
    }

    /// Gives a release the values of an earlier version's, for a version that stands in for it.
    pub fn copy_values(&self, from_version: i64, revision: i64) -> Result<()> {
        self.0.execute(
            "INSERT INTO revision_values (revision_id, variable_id, value)
             SELECT ?2, variable_id, value FROM revision_values
             WHERE revision_id = (SELECT max(id) FROM revisions
                 WHERE version_id = ?1 AND id <> ?2)",
            [from_version, revision],
        )?;
        Ok(())
    }

    /// Who set this value of the round: their ID, if they signed in, and their name.
    pub fn value_setter(&self, file: i64, variable: i64) -> Result<Option<(Option<i64>, String)>> {
        Ok(self
            .0
            .query_row(
                "SELECT l.user_id, l.user FROM log_values x JOIN log l ON l.seq = x.log_seq
                 WHERE l.file_id = ?1 AND x.variable_id = ?2 AND x.value <> ''
                 ORDER BY l.seq DESC LIMIT 1",
                [file, variable],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?)
    }
}

/// Whether nothing has been added to or changed in the workflow that schema 10 made.
fn is_first_workflow(workflow: &Workflow) -> bool {
    let states = [
        ("in_work", "In Work", StateKind::Editable),
        ("released", "Released", StateKind::Released),
        ("minor_edit", "Minor Edit", StateKind::Editable),
        ("obsolete", "Obsolete", StateKind::Obsolete),
    ];
    let transitions = [
        ("release", "Release", 1, 2, Effect::Release),
        ("new-revision", "New Revision", 2, 1, Effect::None),
        ("minor-edit", "Minor Edit", 2, 3, Effect::None),
        (
            "finish-minor-edit",
            "Finish Minor Edit",
            3,
            2,
            Effect::KeepRevision,
        ),
        ("retire", "Retire", 2, 4, Effect::None),
        ("reinstate", "Reinstate", 4, 2, Effect::None),
    ];
    let same_states = workflow
        .states
        .iter()
        .zip(states)
        .zip(1..)
        .all(|((s, first), id)| {
            s.id == id && !s.retired && (s.key.as_str(), s.name.as_str(), s.kind) == first
        });
    let same_transitions =
        workflow
            .transitions
            .iter()
            .zip(transitions)
            .zip(1..)
            .all(|((t, first), id)| {
                t.id == id
                    && !t.retired
                    && t.groups.is_empty()
                    && (t.key.as_str(), t.name.as_str(), t.from, t.to, t.effect) == first
            });
    workflow.states.len() == states.len()
        && workflow.transitions.len() == transitions.len()
        && same_states
        && same_transitions
}

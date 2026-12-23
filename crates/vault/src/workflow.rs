//! States and the transitions between them. They start as the four states and six moves that the
//! spec charts, and an administrator can change them.

use std::collections::{BTreeMap, HashSet};
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::actions::{self, ActionInput, TransitionAction};
use crate::admin::{check_name_of, rights};
use crate::db::Tx;
use crate::error::{Error, Result};
use crate::{Actor, FileInfo, KeyInfo, Right, Vault};

/// The four states a vault starts with. An answer about a file in a state that was added later
/// gives the one of these that behaves the most like it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    InWork,
    Released,
    MinorEdit,
    Obsolete,
}

/// What can be done with a file in a state.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StateKind {
    /// It can be checked out.
    #[default]
    Editable,
    Released,
    /// Neither, such as while waiting for approval.
    Locked,
    Obsolete,
}

/// What a transition does to the revision.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Effect {
    None,
    /// The next revision, checked by and date.
    Release,
    /// Released again on the same revision.
    KeepRevision,
}

/// The six transitions a vault starts with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Full release, which sets the next revision.
    Release,
    NewRevision,
    MinorEdit,
    /// Back to Released on the same revision.
    FinishMinorEdit,
    Retire,
    Reinstate,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkflowState {
    pub id: i64,
    pub key: String,
    pub name: String,
    pub kind: StateKind,
    pub order: u32,
    pub retired: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Transition {
    pub id: i64,
    pub key: String,
    pub name: String,
    pub from: i64,
    pub to: i64,
    pub effect: Effect,
    /// Who may use it. None means everyone who may edit.
    pub groups: Vec<i64>,
    /// The values to give when using it.
    pub asks: Vec<Ask>,
    pub comment_required: bool,
    /// Refused to whoever checked the file.
    pub not_by_checker: bool,
    /// What is done to a file that goes this way.
    pub actions: Vec<TransitionAction>,
    pub order: u32,
    pub retired: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Workflow {
    pub changed: i64,
    pub states: Vec<WorkflowState>,
    pub transitions: Vec<Transition>,
}

/// A whole workflow to change to. Unknown fields are refused, so that a program which knows more
/// than this server never seems to have been understood.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkflowInput {
    /// The number it was read with.
    pub changed: i64,
    pub states: Vec<StateInput>,
    pub transitions: Vec<TransitionInput>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StateInput {
    /// Left out, 0 or negative for a new one.
    pub id: Option<i64>,
    pub key: Option<String>,
    pub name: String,
    pub kind: StateKind,
    /// Taken from the place in the list, whatever is given here.
    #[serde(default)]
    pub order: u32,
    #[serde(default)]
    pub retired: bool,
}

/// A value that a transition asks for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ask {
    /// The variable's name now.
    #[serde(default)]
    pub variable: String,
    /// What is stored, so that a renamed variable is still meant.
    #[serde(default)]
    pub variable_id: i64,
    pub label: String,
    #[serde(default)]
    pub required: bool,
    #[serde(default)]
    pub prefill: Prefill,
}

/// What a program may put in the box in advance.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Prefill {
    #[default]
    None,
    Initials,
    Today,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AskInput {
    /// Any name the variable has or had.
    pub variable: String,
    /// Sent back with what was read, and not looked at.
    #[serde(default)]
    pub variable_id: Option<i64>,
    pub label: String,
    #[serde(default)]
    pub required: bool,
    #[serde(default)]
    pub prefill: Prefill,
}

/// A state, by ID or key.
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum StateRef {
    Id(i64),
    Key(String),
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TransitionInput {
    pub id: Option<i64>,
    pub key: Option<String>,
    pub name: String,
    pub from: StateRef,
    pub to: StateRef,
    pub effect: Effect,
    #[serde(default)]
    pub groups: Vec<i64>,
    #[serde(default)]
    pub asks: Vec<AskInput>,
    #[serde(default)]
    pub comment_required: bool,
    #[serde(default)]
    pub not_by_checker: bool,
    /// Left out, they stay as they are.
    #[serde(default)]
    pub actions: Option<Vec<ActionInput>>,
    #[serde(default)]
    pub order: u32,
    #[serde(default)]
    pub retired: bool,
}

/// Which transition is meant.
#[derive(Debug, Clone, Copy)]
pub enum Which {
    /// One of the six there were at the start.
    Action(Action),
    Id(i64),
    /// The key of any transition.
    Key(&'static str),
}

pub const MAX_COMMENT: usize = 1000;

/// What goes with a use of a transition.
#[derive(Debug, Clone, Default)]
pub struct Said {
    pub comment: Option<String>,
    /// Variable names to values, for what the transition asks.
    pub values: BTreeMap<String, String>,
}

impl State {
    pub const ALL: [Self; 4] = [
        Self::InWork,
        Self::Released,
        Self::MinorEdit,
        Self::Obsolete,
    ];

    /// Where one of the first six transitions leads in the workflow a vault starts with.
    pub fn after(self, action: Action) -> Option<Self> {
        use Action as A;
        match (self, action) {
            (Self::InWork, A::Release) => Some(Self::Released),
            (Self::Released, A::NewRevision) => Some(Self::InWork),
            (Self::Released, A::MinorEdit) => Some(Self::MinorEdit),
            (Self::MinorEdit, A::FinishMinorEdit) => Some(Self::Released),
            (Self::Released, A::Retire) => Some(Self::Obsolete),
            (Self::Obsolete, A::Reinstate) => Some(Self::Released),
            _ => None,
        }
    }

    /// Whether the content may change.
    pub fn is_editable(self) -> bool {
        matches!(self, Self::InWork | Self::MinorEdit)
    }

    /// The key it is stored under.
    pub(crate) fn id(self) -> &'static str {
        match self {
            Self::InWork => "in_work",
            Self::Released => "released",
            Self::MinorEdit => "minor_edit",
            Self::Obsolete => "obsolete",
        }
    }

    pub(crate) fn kind(self) -> StateKind {
        match self {
            Self::InWork | Self::MinorEdit => StateKind::Editable,
            Self::Released => StateKind::Released,
            Self::Obsolete => StateKind::Obsolete,
        }
    }
}

impl fmt::Display for State {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InWork => "In Work",
            Self::Released => "Released",
            Self::MinorEdit => "Minor Edit",
            Self::Obsolete => "Obsolete",
        })
    }
}

impl Action {
    pub const ALL: [Self; 6] = [
        Self::Release,
        Self::NewRevision,
        Self::MinorEdit,
        Self::FinishMinorEdit,
        Self::Retire,
        Self::Reinstate,
    ];

    /// The key of its transition.
    pub fn key(self) -> &'static str {
        match self {
            Self::Release => "release",
            Self::NewRevision => "new-revision",
            Self::MinorEdit => "minor-edit",
            Self::FinishMinorEdit => "finish-minor-edit",
            Self::Retire => "retire",
            Self::Reinstate => "reinstate",
        }
    }
}

impl fmt::Display for Action {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.key().replace('-', " "))
    }
}

/// The states that can be reached from one by moves that release nothing, without passing
/// through a released or obsolete state, and what the releases met on the way do.
pub(crate) fn releases_from(workflow: &Workflow, state: i64) -> HashSet<bool> {
    let mut seen = vec![state];
    // True for a release that keeps the revision.
    let mut found = HashSet::new();
    let mut next = 0;
    while next < seen.len() {
        let from = seen[next];
        next += 1;
        for t in workflow.transitions.iter().filter(|t| !t.retired) {
            if t.from != from {
                continue;
            }
            match t.effect {
                Effect::Release => _ = found.insert(false),
                Effect::KeepRevision => _ = found.insert(true),
                Effect::None => {
                    let open = workflow.states.iter().any(|s| {
                        s.id == t.to && matches!(s.kind, StateKind::Editable | StateKind::Locked)
                    });
                    if open && !seen.contains(&t.to) {
                        seen.push(t.to);
                    }
                }
            }
        }
    }
    found
}

/// The revision a file in this state gets when it is next released.
pub(crate) fn next_revision(workflow: &Workflow, state: &str, latest: Option<u32>) -> u32 {
    let Some(latest) = latest else { return 0 };
    let keeps = workflow
        .states
        .iter()
        .find(|s| s.key == state)
        .is_some_and(|s| releases_from(workflow, s.id) == HashSet::from([true]));
    if keeps { latest } else { latest + 1 }
}

/// The one of the four first states that behaves the most like this one.
pub(crate) fn nearest(workflow: &Workflow, key: &str, kind: StateKind) -> State {
    let built_in = State::ALL.into_iter().find(|s| s.id() == key);
    if let Some(state) = built_in.filter(|s| s.kind() == kind) {
        return state;
    }
    match kind {
        StateKind::Editable => {
            let id = workflow.states.iter().find(|s| s.key == key).map(|s| s.id);
            if id.is_some_and(|id| releases_from(workflow, id) == HashSet::from([true])) {
                State::MinorEdit
            } else {
                State::InWork
            }
        }
        StateKind::Released | StateKind::Locked => State::Released,
        StateKind::Obsolete => State::Obsolete,
    }
}

/// The state new files are in.
pub(crate) fn start(workflow: &Workflow) -> Result<&WorkflowState> {
    workflow
        .states
        .iter()
        .find(|s| !s.retired)
        .ok_or_else(|| Error::Invalid("the workflow has no states".into()))
}

/// Whether a key's user may use a transition, going by its groups.
pub(crate) fn permitted(tx: &Tx, key: &KeyInfo, transition: &Transition) -> Result<bool> {
    let rights = rights(tx, key)?;
    if !key.can_write || !rights.contains(&Right::View) {
        return Ok(false);
    }
    if transition.groups.is_empty() {
        return Ok(rights.contains(&Right::Edit));
    }
    let Some(user) = key.user_id else {
        return Ok(false);
    };
    let user = tx.user(user)?;
    Ok(user.is_some_and(|u| u.enabled && u.groups.iter().any(|g| transition.groups.contains(g))))
}

impl Vault {
    pub fn workflow(&self) -> Result<Workflow> {
        self.db.read(|tx| tx.workflow())
    }

    /// The transitions that a key's user can use on a file now.
    pub fn transitions_for(&self, key: &KeyInfo, name: &str) -> Result<Vec<Transition>> {
        let file: FileInfo = self.file(name)?;
        self.db.read(|tx| {
            let workflow = tx.workflow()?;
            let state = workflow.states.iter().find(|s| s.key == file.state_key);
            let mut usable = Vec::new();
            if file.deleted || file.checkout.is_some() {
                return Ok(usable);
            }
            for t in &workflow.transitions {
                let applies = !t.retired
                    && state.is_some_and(|s| s.id == t.from)
                    // There is no revision to keep before the first release.
                    && (t.effect != Effect::KeepRevision || file.revision.is_some());
                if applies && permitted(tx, key, t)? {
                    usable.push(t.clone());
                }
            }
            Ok(usable)
        })
    }

    /// Replaces the workflow, checked as a whole.
    pub fn set_workflow(&self, actor: &Actor, input: &WorkflowInput) -> Result<Workflow> {
        self.db.write(|tx| {
            let old = tx.workflow()?;
            if old.changed != input.changed {
                return Err(Error::Changed);
            }
            let new = resolve(tx, &old, input)?;
            require_files_stay_put(tx, &old, &new)?;
            check(&new)?;
            tx.write_workflow(&new)?;
            tx.insert_admin_log(actor, &changes(&old, &new))?;
            tx.workflow()
        })
    }
}

/// A key made from a name, which nothing else has.
fn key_from(name: &str, joint: char, taken: &HashSet<String>) -> String {
    let lower = name.to_lowercase();
    let parts: Vec<&str> = lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|part| !part.is_empty())
        .collect();
    let base: String = parts.join(&joint.to_string()).chars().take(48).collect();
    let base = if base.is_empty() { "x".into() } else { base };
    let mut key = base.clone();
    let mut number = 1;
    while taken.contains(&key) {
        number += 1;
        key = format!("{base}{joint}{number}");
    }
    key
}

/// The key of one that is new: the one asked for, or one made from its name.
fn new_key_for(
    given: Option<&str>,
    name: &str,
    joint: char,
    taken: &mut HashSet<String>,
) -> Result<String> {
    let key = match given {
        None | Some("") => key_from(name, joint, taken),
        Some(key) => {
            let plain = key.chars().count() <= 64
                && key
                    .chars()
                    .all(|c| c.is_alphanumeric() || c == '-' || c == '_');
            if !plain || taken.contains(key) {
                return Err(Error::Invalid(format!("the key \"{key}\" can't be used")));
            }
            key.to_owned()
        }
    };
    taken.insert(key.clone());
    Ok(key)
}

/// Turns what was asked for into a complete workflow: what is new gets an ID and a key, and what
/// was left out is retired.
fn resolve(tx: &Tx, old: &Workflow, input: &WorkflowInput) -> Result<Workflow> {
    let invalid = |message: String| Error::Invalid(message);
    let mut state_keys: HashSet<String> = old.states.iter().map(|s| s.key.clone()).collect();
    let mut states = Vec::new();
    // The negative IDs that new states were given, with the real ones.
    let mut placeholders = Vec::new();
    let mut next_id = tx.last_id("states")?;
    for state in &input.states {
        check_name_of("state", &state.name)?;
        let known = state.id.filter(|&id| id > 0);
        let (id, key) = match known {
            Some(id) => {
                let before = old
                    .states
                    .iter()
                    .find(|s| s.id == id)
                    .ok_or_else(|| invalid(format!("there is no state number {id}")))?;
                if state.key.as_ref().is_some_and(|key| *key != before.key) {
                    return Err(invalid("the key of a state can't change".into()));
                }
                (id, before.key.clone())
            }
            None => {
                next_id += 1;
                if let Some(placeholder) = state.id.filter(|&id| id < 0) {
                    placeholders.push((placeholder, next_id));
                }
                let key = new_key_for(state.key.as_deref(), &state.name, '_', &mut state_keys)?;
                (next_id, key)
            }
        };
        states.push(WorkflowState {
            id,
            key,
            name: state.name.clone(),
            kind: state.kind,
            order: 0,
            retired: state.retired,
        });
    }
    states.extend(
        old.states
            .iter()
            .filter(|before| input.states.iter().all(|s| s.id != Some(before.id)))
            .map(|before| WorkflowState {
                retired: true,
                ..before.clone()
            }),
    );

    let state_of = |wanted: &StateRef| -> Result<i64> {
        let found = match wanted {
            StateRef::Id(id) if *id < 0 => placeholders.iter().find(|p| p.0 == *id).map(|p| p.1),
            StateRef::Id(id) => states.iter().find(|s| s.id == *id).map(|s| s.id),
            StateRef::Key(key) => states.iter().find(|s| s.key == *key).map(|s| s.id),
        };
        found.ok_or_else(|| invalid("a transition names a state that isn't there".into()))
    };
    let known_groups: Vec<i64> = tx.groups()?.iter().map(|g| g.id).collect();
    let mut keys: HashSet<String> = old.transitions.iter().map(|t| t.key.clone()).collect();
    let mut transitions = Vec::new();
    let mut next_id = tx.last_id("transitions")?;
    for t in &input.transitions {
        check_name_of("transition", &t.name)?;
        let (id, key) = match t.id.filter(|&id| id > 0) {
            Some(id) => {
                let before = old
                    .transitions
                    .iter()
                    .find(|t| t.id == id)
                    .ok_or_else(|| invalid(format!("there is no transition number {id}")))?;
                if t.key.as_ref().is_some_and(|key| *key != before.key) {
                    return Err(invalid("the key of a transition can't change".into()));
                }
                (id, before.key.clone())
            }
            None => {
                next_id += 1;
                let key = new_key_for(t.key.as_deref(), &t.name, '-', &mut keys)?;
                (next_id, key)
            }
        };
        let mut groups = t.groups.clone();
        groups.sort_unstable();
        groups.dedup();
        if let Some(group) = groups.iter().find(|g| !known_groups.contains(g)) {
            return Err(invalid(format!("there is no group number {group}")));
        }
        transitions.push(Transition {
            id,
            key,
            name: t.name.clone(),
            from: state_of(&t.from)?,
            to: state_of(&t.to)?,
            effect: t.effect,
            groups,
            asks: asks(tx, &t.asks)?,
            comment_required: t.comment_required,
            not_by_checker: t.not_by_checker,
            actions: {
                let kept = old.transitions.iter().find(|o| Some(o.id) == t.id);
                let kept = kept.map_or(&[][..], |o| &o.actions);
                match &t.actions {
                    Some(given) => actions::actions(tx, given, kept)?,
                    None => kept.to_vec(),
                }
            },
            order: 0,
            retired: t.retired,
        });
    }
    transitions.extend(
        old.transitions
            .iter()
            .filter(|before| input.transitions.iter().all(|t| t.id != Some(before.id)))
            .map(|before| Transition {
                retired: true,
                ..before.clone()
            }),
    );
    for (order, state) in (1..).zip(&mut states) {
        state.order = order;
    }
    for (order, t) in (1..).zip(&mut transitions) {
        t.order = order;
    }
    Ok(Workflow {
        changed: old.changed + 1,
        states,
        transitions,
    })
}

/// Only variables that nothing but a transition may set can be asked for.
fn asks(tx: &Tx, asked: &[AskInput]) -> Result<Vec<Ask>> {
    let variables = tx.variables()?;
    let mut asks: Vec<Ask> = Vec::new();
    for input in asked {
        check_name_of("label", &input.label)?;
        let id = tx.variable_named(&input.variable)?;
        let variable = variables.iter().find(|v| Some(v.id) == id);
        let Some(variable) = variable.filter(|v| v.set_by_transition) else {
            return Err(Error::Invalid(format!(
                "{} can't be asked for: it isn't a variable that only a transition sets",
                input.variable
            )));
        };
        if asks.iter().any(|ask| ask.variable_id == variable.id) {
            return Err(Error::Invalid(format!("{} is asked twice", variable.name)));
        }
        asks.push(Ask {
            variable: variable.name.clone(),
            variable_id: variable.id,
            label: input.label.clone(),
            required: input.required,
            prefill: input.prefill,
        });
    }
    Ok(asks)
}

/// The rules every workflow keeps.
fn check(workflow: &Workflow) -> Result<()> {
    let invalid = |message: String| Err(Error::Invalid(message));
    let mut ids = HashSet::new();
    let mut names = HashSet::new();
    for state in &workflow.states {
        if !ids.insert(state.id) {
            return invalid(format!("{} is listed twice", state.name));
        }
        if !names.insert(state.name.to_lowercase()) {
            return invalid(format!("two states are called {}", state.name));
        }
    }
    let mut ids = HashSet::new();
    if !workflow.transitions.iter().all(|t| ids.insert(t.id)) {
        return invalid("a transition is listed twice".into());
    }
    let start = start(workflow)?;
    if start.kind != StateKind::Editable {
        return invalid(format!(
            "{} is where files start, so it must be editable",
            start.name
        ));
    }
    let live: Vec<&Transition> = workflow.transitions.iter().filter(|t| !t.retired).collect();
    let state = |id: i64| workflow.states.iter().find(|s| s.id == id);
    for t in &live {
        let (Some(from), Some(to)) = (state(t.from), state(t.to)) else {
            return invalid(format!("{} leads to nowhere", t.name));
        };
        if from.retired || to.retired {
            return invalid(format!("{} uses a retired state", t.name));
        }
        if t.effect != Effect::None
            && !(matches!(from.kind, StateKind::Editable | StateKind::Locked)
                && to.kind == StateKind::Released)
        {
            return invalid(format!(
                "{} releases, so it must go from an editable or locked state to a released one",
                t.name
            ));
        }
    }
    // Or a file would count as released without ever having been given a revision.
    for t in &live {
        let kind = |id: i64| state(id).map(|s| s.kind);
        if t.effect == Effect::None
            && matches!(kind(t.from), Some(StateKind::Editable | StateKind::Locked))
            && kind(t.to) == Some(StateKind::Released)
        {
            return invalid(format!(
                "{} leads to a released state, so it has to release",
                t.name
            ));
        }
    }
    if !live.iter().any(|t| t.effect == Effect::Release) {
        return invalid("there has to be a transition that releases".into());
    }
    let mut reached = vec![start.id];
    let mut next = 0;
    while next < reached.len() {
        let from = reached[next];
        for t in live.iter().filter(|t| t.from == from) {
            if !reached.contains(&t.to) {
                reached.push(t.to);
            }
        }
        next += 1;
    }
    for state in workflow.states.iter().filter(|s| !s.retired) {
        if !reached.contains(&state.id) {
            return invalid(format!("{} can't be reached", state.name));
        }
        if state.kind == StateKind::Editable && releases_from(workflow, state.id).len() > 1 {
            return invalid(format!(
                "from {} a file could be released both on a new revision and on the same one",
                state.name
            ));
        }
    }
    Ok(())
}

/// Files must not find their state gone, or meaning something else.
fn require_files_stay_put(tx: &Tx, old: &Workflow, new: &Workflow) -> Result<()> {
    for state in &new.states {
        let Some(before) = old.states.iter().find(|s| s.id == state.id) else {
            continue;
        };
        let newly_retired = state.retired && !before.retired;
        if !newly_retired && state.kind == before.kind {
            continue;
        }
        let count = tx.files_in_state(&state.key)?;
        if count > 0 {
            let what = if newly_retired {
                "can't be retired"
            } else {
                "can't change its kind"
            };
            let files = if count == 1 { "file is" } else { "files are" };
            return Err(Error::Conflict(format!(
                "{} {what}, because {count} {files} in it",
                before.name
            )));
        }
    }
    Ok(())
}

/// What the admin log says about a change.
fn changes(old: &Workflow, new: &Workflow) -> String {
    let mut what = Vec::new();
    for state in &new.states {
        match old.states.iter().find(|s| s.id == state.id) {
            None => what.push(format!("added state {}", state.name)),
            Some(before) if before.retired != state.retired || before.kind != state.kind => {
                what.push(format!("changed state {}", state.name));
            }
            Some(before) if before.name != state.name => {
                what.push(format!("renamed state {} to {}", before.name, state.name));
            }
            Some(_) => {}
        }
    }
    for t in &new.transitions {
        let same = |before: &Transition| {
            Transition {
                order: t.order,
                ..before.clone()
            } == *t
        };
        match old.transitions.iter().find(|b| b.id == t.id) {
            None => what.push(format!("added transition {}", t.name)),
            Some(before) if !same(before) => what.push(format!("changed transition {}", t.name)),
            Some(_) => {}
        }
    }
    if what.is_empty() {
        "changed the workflow: order only".to_owned()
    } else {
        format!("changed the workflow: {}", what.join(", "))
    }
}

//! The four states a file can be in, and the only ways to get from one to another.

use std::fmt;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    InWork,
    Released,
    MinorEdit,
    Obsolete,
}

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

/// Every allowed move, as charted in the spec. Anything not listed here is refused.
const MOVES: [(State, Action, State); 6] = [
    (State::InWork, Action::Release, State::Released),
    (State::Released, Action::NewRevision, State::InWork),
    (State::Released, Action::MinorEdit, State::MinorEdit),
    (State::MinorEdit, Action::FinishMinorEdit, State::Released),
    (State::Released, Action::Retire, State::Obsolete),
    (State::Obsolete, Action::Reinstate, State::Released),
];

impl State {
    pub const ALL: [Self; 4] = [
        Self::InWork,
        Self::Released,
        Self::MinorEdit,
        Self::Obsolete,
    ];

    pub fn after(self, action: Action) -> Option<Self> {
        MOVES
            .into_iter()
            .find(|&(from, by, _)| from == self && by == action)
            .map(|(_, _, to)| to)
    }

    /// Whether the content may change.
    pub fn is_editable(self) -> bool {
        matches!(self, Self::InWork | Self::MinorEdit)
    }

    /// The text stored in the database.
    pub(crate) fn id(self) -> &'static str {
        match self {
            Self::InWork => "in_work",
            Self::Released => "released",
            Self::MinorEdit => "minor_edit",
            Self::Obsolete => "obsolete",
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

    /// The text stored in the change log.
    pub(crate) fn id(self) -> &'static str {
        match self {
            Self::Release => "release",
            Self::NewRevision => "new_revision",
            Self::MinorEdit => "minor_edit",
            Self::FinishMinorEdit => "finish_minor_edit",
            Self::Retire => "retire",
            Self::Reinstate => "reinstate",
        }
    }
}

impl fmt::Display for Action {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.id().replace('_', " "))
    }
}

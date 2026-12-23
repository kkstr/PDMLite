//! What a user may do. A user has the rights of all their groups together.

use std::collections::BTreeSet;
use std::fmt;

use serde::{Deserialize, Serialize};

/// In the order in which they are listed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Right {
    /// See and download.
    View,
    /// Add, check out and in, and undo one's own check-out.
    Edit,
    /// Rename and move.
    Rename,
    /// Delete and recover.
    Delete,
    /// Make and remove folders.
    Folders,
    /// Manage users, groups, variables and the workflow, and undo others' check-outs.
    Admin,
}

pub type Rights = BTreeSet<Right>;

impl Right {
    pub const ALL: [Self; 6] = [
        Self::View,
        Self::Edit,
        Self::Rename,
        Self::Delete,
        Self::Folders,
        Self::Admin,
    ];

    /// The text stored in the database.
    pub(crate) fn id(self) -> &'static str {
        match self {
            Self::View => "view",
            Self::Edit => "edit",
            Self::Rename => "rename",
            Self::Delete => "delete",
            Self::Folders => "folders",
            Self::Admin => "admin",
        }
    }
}

impl fmt::Display for Right {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.id())
    }
}

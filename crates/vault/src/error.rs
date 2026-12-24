use std::io;
use std::path::{Path, PathBuf};

use crate::Checksum;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("\"{name}\" can't be used as a file name: {reason}")]
    InvalidName { name: String, reason: &'static str },
    #[error("there is already a file called \"{0}\" in the vault")]
    NameTaken(String),
    #[error("there is no file called \"{0}\" in the vault")]
    NoSuchFile(String),
    #[error("\"{name}\" is now called \"{current}\"")]
    Renamed { name: String, current: String },
    #[error("\"{0}\" is listed more than once")]
    ListedTwice(String),
    #[error("a new name can't change the type of \"{0}\"")]
    TypeChanged(String),
    #[error(
        "\"{name}\" is used by {}, which must be updated at the same time; rename or move it from SOLIDWORKS or File Explorer", users.join(", ")
    )]
    NeedsUpdates { name: String, users: Vec<String> },
    #[error("\"{0}\" changed in the vault meanwhile; nothing was renamed or moved, so try again")]
    Outdated(String),
    #[error("\"{0}\" has been deleted; recover it first")]
    Deleted(String),
    #[error("\"{0}\" is not deleted")]
    NotDeleted(String),
    #[error("\"{name}\" can't be deleted, because the latest version of \"{parent}\" uses it")]
    StillUsed { name: String, parent: String },
    #[error(
        "\"{name}\" is used at both version {first} and version {second}, and one folder can only hold one of them"
    )]
    MixedVersions {
        name: String,
        first: u32,
        second: u32,
    },
    #[error("\"{name}\" has no version {number}")]
    NoSuchVersion { name: String, number: u32 },

    #[error("\"{name}\" is already checked out by {user} on {computer}")]
    CheckedOut {
        name: String,
        user: String,
        computer: String,
    },
    #[error("\"{0}\" is not checked out")]
    NotCheckedOut(String),

    #[error("\"{name}\" is {state}, so it can't be checked out")]
    NotEditable { name: String, state: String },
    #[error("\"{name}\" is {state}, so \"{action}\" isn't possible")]
    NotAllowed {
        name: String,
        state: String,
        action: String,
    },
    #[error("\"{name}\" can't be released until these are sorted out: {}", problems.join("; "))]
    NotReady { name: String, problems: Vec<String> },
    #[error(
        "\"{0}\" was added from File Explorer, so nobody has read its properties and references. Open it in SOLIDWORKS and check it in once"
    )]
    Unread(String),
    #[error("\"{0}\" has been released, so it can't be deleted; retire it instead")]
    EverReleased(String),

    #[error("the data card has no field called \"{0}\"")]
    NoSuchField(String),
    #[error("\"{0}\" is set by the vault and can't be typed in")]
    VaultField(String),

    #[error("\"{0}\" can't reference itself")]
    SelfReference(String),
    #[error("\"{0}\" is listed as a reference more than once; use a quantity instead")]
    DuplicateReference(String),
    #[error("the quantity for \"{0}\" must be at least 1")]
    ZeroQuantity(String),
    #[error(
        "the last version of \"{0}\" had references, so this check-in must say what it references now"
    )]
    ReferencesNotStated(String),

    #[error("the username or password is not right")]
    SignInRefused,
    #[error(
        "\"{0}\" has a key made with pdm key-add, which signing in doesn't replace; revoke it first with pdm key-revoke"
    )]
    HandMadeKey(String),
    #[error("a username can't be empty, longer than 64 characters or start or end with a space")]
    BadUsername,
    #[error("a password needs at least 8 characters, and no more than 1000 bytes")]
    BadPassword,
    #[error("that can't be used as a computer name")]
    BadComputer,
    #[error("the password could not be hashed")]
    Hashing,
    #[error("\"{0}\" already has a key; revoke it first")]
    KeyExists(String),
    #[error("\"{0}\" has no key")]
    NoSuchKey(String),

    /// A request that can't be right, in a plain sentence.
    #[error("{0}")]
    Invalid(String),
    /// A request that clashes with what is there.
    #[error("{0}")]
    Conflict(String),
    #[error("{0}")]
    NotFound(String),
    /// The user doesn't have the right.
    #[error("{0}")]
    Forbidden(String),
    #[error("someone else changed it meanwhile; read it again")]
    Changed,
    #[error("there has to be at least one enabled administrator who can sign in")]
    LastAdministrator,

    #[error("the content received (checksum {actual}) is not what was sent (checksum {expected})")]
    ChecksumMismatch {
        expected: Checksum,
        actual: Checksum,
    },
    #[error("stored file {} is {problem}", path.display())]
    Damaged {
        path: PathBuf,
        problem: &'static str,
    },
    #[error("the finished copy did not pass its check: {0}")]
    BadCopy(String),

    #[error("{} is not a vault", .0.display())]
    NotAVault(PathBuf),
    #[error("{} is not a vault backup", .0.display())]
    NotABackup(PathBuf),
    #[error("{} is a backup; restore it to a new folder before using it", .0.display())]
    IsABackup(PathBuf),
    #[error("{} already exists and is not an empty folder", .0.display())]
    DestinationInUse(PathBuf),
    #[error(
        "this vault was made by a newer version of PDMLite (schema {found}, this one knows {known})"
    )]
    TooNew { found: u32, known: u32 },

    #[error("database: {0}")]
    Database(#[from] rusqlite::Error),
    #[error("{context}: {source}")]
    Io { context: String, source: io::Error },
}

impl Error {
    /// Says which file a refusal is about, when one of several was being handled.
    pub(crate) fn about(self, name: &str) -> Self {
        let named = |message: String| {
            if message.contains(name) {
                message
            } else {
                format!("\"{name}\": {message}")
            }
        };
        match self {
            Self::Invalid(message) => Self::Invalid(named(message)),
            Self::Conflict(message) => Self::Conflict(named(message)),
            Self::Forbidden(message) => Self::Forbidden(named(message)),
            other => other,
        }
    }
}

/// Attaches the path to an I/O error, which on its own never says which file it was about.
pub(crate) trait IoContext<T> {
    fn at(self, path: &Path) -> Result<T>;
}

impl<T> IoContext<T> for io::Result<T> {
    fn at(self, path: &Path) -> Result<T> {
        self.map_err(|source| Error::Io {
            context: path.display().to_string(),
            source,
        })
    }
}

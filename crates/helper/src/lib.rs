//! What the Windows programs share: the connection to the server, the settings, and the vault
//! folder in File Explorer.

pub mod api;
pub mod client;
#[cfg(windows)]
pub mod dropped;
#[cfg(windows)]
pub mod explorer;
mod secret;
pub mod settings;
#[cfg(windows)]
pub mod shell;

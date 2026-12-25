use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result};
use clap::Parser;
use tokio::net::TcpListener;

/// Serves a vault over HTTP. Set the password to sign in with by `pdm password-set`, or make a key
/// for each computer with `pdm key-add`.
#[derive(Parser)]
#[command(name = "pdm-server", version)]
struct Cli {
    /// The vault folder
    #[arg(long, env = "PDM_VAULT")]
    vault: PathBuf,
    /// Address to listen on. The connection is not encrypted, so only listen beyond this machine
    /// on an encrypted network such as Tailscale
    #[arg(long, env = "PDM_LISTEN", default_value = "127.0.0.1:7300")]
    listen: SocketAddr,
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    // Also brings an older vault up to date before the first request. It stays open until the end,
    // because SQLite removes the files beside the database with the last connection. On a full disk
    // it couldn't make them again, and then nothing could be downloaded either.
    let vault = vault::Vault::open(&cli.vault)?;
    tokio::spawn(keep_tidy(cli.vault.clone(), Duration::from_secs(60 * 60)));
    let listener = TcpListener::bind(cli.listen)
        .await
        .with_context(|| format!("listening on {}", cli.listen))?;
    println!(
        "Serving {} on http://{}",
        cli.vault.display(),
        listener.local_addr()?
    );
    axum::serve(listener, pdm_server::app(cli.vault))
        .with_graceful_shutdown(stop_requested())
        .await?;
    drop(vault);
    Ok(())
}

const DAY: Duration = Duration::from_secs(24 * 60 * 60);

/// Tidies up at the start and then after every such time.
async fn keep_tidy(root: PathBuf, every: Duration) {
    loop {
        let root = root.clone();
        let _ = tokio::task::spawn_blocking(move || tidy(&root)).await;
        tokio::time::sleep(every).await;
    }
}

/// Removes what cut-off uploads left, and content that check-ins replaced, both more than a day ago.
/// That leaves a backup that is being made the time to copy the content. Housekeeping
/// only, so a failure is no reason to stop.
fn tidy(root: &Path) {
    let vault = match vault::Vault::open(root) {
        Ok(vault) => vault,
        Err(e) => return eprintln!("could not tidy up: {e}"),
    };
    if let Err(e) = vault.clean_incoming(DAY) {
        eprintln!("could not remove old temporary files: {e}");
    }
    if let Err(e) = vault.clean_overwritten(DAY) {
        eprintln!("could not remove content that was replaced: {e}");
    }
}

/// Ctrl+C, or a stop from the Linux service manager. Requests in progress are finished first.
async fn stop_requested() {
    let ctrl_c = async {
        if tokio::signal::ctrl_c().await.is_err() {
            std::future::pending::<()>().await;
        }
    };
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        if let Ok(mut terminate) = signal(SignalKind::terminate()) {
            tokio::select! {
                () = ctrl_c => {}
                _ = terminate.recv() => {}
            }
            return;
        }
    }
    ctrl_c.await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::File;
    use std::time::SystemTime;

    /// Not only at the start: after a crash that comes too soon for what the crash left.
    #[tokio::test]
    async fn leftovers_go_while_the_server_runs() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("vault");
        drop(vault::Vault::create(&root).unwrap());
        let tidying = tokio::spawn(keep_tidy(root.clone(), Duration::from_millis(50)));
        tokio::time::sleep(Duration::from_millis(500)).await;

        let (old, new) = (root.join("incoming/old"), root.join("incoming/new"));
        File::create(&new).unwrap();
        let file = File::create(&old).unwrap();
        file.set_modified(SystemTime::now() - DAY * 2).unwrap();
        drop(file);
        for _ in 0..200 {
            if !old.exists() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(!old.exists(), "it was kept");
        assert!(new.exists(), "a new one may still be in use");
        tidying.abort();
    }
}

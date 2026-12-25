use std::net::SocketAddr;
use std::path::PathBuf;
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
    // Housekeeping only, so a failure is no reason to stay down.
    if let Err(e) = vault.clean_incoming(Duration::from_secs(24 * 60 * 60)) {
        eprintln!("could not remove old temporary files: {e}");
    }
    let root = cli.vault.clone();
    tokio::spawn(async move {
        loop {
            let root = root.clone();
            let _ = tokio::task::spawn_blocking(move || clean_overwritten(&root)).await;
            tokio::time::sleep(Duration::from_secs(60 * 60)).await;
        }
    });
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

/// Removes content that check-ins replaced more than a day ago, which leaves a backup that is being
/// made the time to copy it. Also housekeeping.
fn clean_overwritten(root: &std::path::Path) {
    let removed = vault::Vault::open(root)
        .and_then(|vault| vault.clean_overwritten(Duration::from_secs(24 * 60 * 60)));
    if let Err(e) = removed {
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

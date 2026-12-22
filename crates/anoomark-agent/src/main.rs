// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2026 ANOO Intelligence, LLC

//! `anoomark-agent` binary.

use std::future::Future;
use std::path::PathBuf;

use anoomark_agent::{api, backup, build, config::Config};
use anyhow::{Context, Result};
use clap::Parser;

#[cfg(windows)]
mod service;

/// Shown under `--help`.
const NOTICE: &str = "\
AnooMark comes with ABSOLUTELY NO WARRANTY, to the extent permitted by law.
Pre-release software: test it on your own printers before you rely on it.
Free software under the GNU AGPL v3; source: https://github.com/anoo-ai/anoomark";

/// AnooMark edge agent: print queue, printer status and ERP connectors.
#[derive(Parser)]
#[command(name = "anoomark-agent", version, about, after_help = NOTICE)]
struct Args {
    /// Configuration file.
    #[arg(short, long, default_value = "agent.toml")]
    config: PathBuf,

    /// Subcommands; without one the agent runs in the foreground.
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(clap::Subcommand)]
enum Command {
    /// Print a new random API token and the `[[users]]` entry for it.
    /// Give the token to the user; only its SHA-256 goes in the config.
    NewToken {
        /// User name for the printed config entry.
        #[arg(long, default_value = "name")]
        user: String,
    },
    /// Copy the config, templates, audit log and print jobs to a new folder
    /// under `backup_dir` and check the copy. Safe while the agent runs.
    Backup,
    /// Put the templates back from a backup, and the audit log if the
    /// current one is damaged. Stop the agent first. Current files are set
    /// aside, not deleted.
    Restore {
        /// Backup folder, e.g. backups/20261222T074500Z-v0.3.0
        from: PathBuf,
    },
    /// Windows service operations.
    #[cfg(windows)]
    Service {
        /// Subcommand action to perform.
        #[command(subcommand)]
        action: ServiceAction,
    },
}

#[cfg(windows)]
#[derive(clap::Subcommand)]
enum ServiceAction {
    /// Install the Windows service.
    Install {
        /// Service name.
        #[arg(long, default_value = service::DEFAULT_NAME)]
        name: String,

        /// Path to configuration file.
        #[arg(short, long, default_value = "agent.toml")]
        config: PathBuf,
    },
    /// Uninstall the Windows service.
    Uninstall {
        /// Service name.
        #[arg(long, default_value = service::DEFAULT_NAME)]
        name: String,
    },
    /// Run the Windows service (entry point started by the Service Control Manager).
    Run {
        /// Service name.
        #[arg(long, default_value = service::DEFAULT_NAME)]
        name: String,

        /// Path to configuration file.
        #[arg(short, long, default_value = "agent.toml")]
        config: PathBuf,
    },
}

/// Runs the AnooMark edge agent server until the `shutdown` future resolves.
pub async fn serve(
    config_path: PathBuf,
    shutdown: impl Future<Output = ()> + Send + 'static,
) -> Result<()> {
    let text = std::fs::read_to_string(&config_path)
        .with_context(|| format!("reading {}", config_path.display()))?;
    let config = Config::from_toml(&text)?;
    // Before anything opens the data: a new version may change it.
    if let Some(dir) = backup::before_new_version(&config, &config_path)
        .context("backing up before the first start of this version")?
    {
        tracing::info!("new version: backed up to {}", dir.display());
    }

    let secret = match &config.auth_secret_file {
        Some(p) => Some(
            std::fs::read_to_string(p)
                .with_context(|| format!("reading auth_secret_file {}", p.display()))?
                .trim()
                .to_string(),
        )
        .filter(|s| !s.is_empty()),
        None => std::env::var(&config.auth_secret_env).ok(),
    }
    .filter(|s| !s.is_empty());
    if secret.is_none() && config.users.is_empty() {
        anyhow::ensure!(
            config.listen.ip().is_loopback(),
            "refusing to listen on {} without [[users]] or an API secret: add users (anoomark-agent new-token) or set the {} environment variable",
            config.listen,
            config.auth_secret_env
        );
        tracing::warn!(
            "no API secret set ({}); accepting unauthenticated requests on loopback only",
            config.auth_secret_env
        );
    }

    let state = build(&config, secret)?;
    let app = api::router(state.clone());
    let Some(tls) = &config.tls else {
        if !config.listen.ip().is_loopback() {
            tracing::warn!(
                "serving plain HTTP on {}: the API secret crosses the network unencrypted; add [tls] or put a TLS tunnel or proxy in front",
                config.listen
            );
        }
        tracing::info!(
            printers = config.printers.len(),
            templates = state.templates.len(),
            "listening on http://{}",
            config.listen
        );
        let listener = tokio::net::TcpListener::bind(config.listen).await?;
        axum::serve(listener, app)
            .with_graceful_shutdown(shutdown)
            .await?;
        return Ok(());
    };
    let rustls = axum_server::tls_rustls::RustlsConfig::from_pem_file(&tls.cert, &tls.key)
        .await
        .with_context(|| {
            format!(
                "loading TLS certificate {} and key {}",
                tls.cert.display(),
                tls.key.display()
            )
        })?;
    tracing::info!(
        printers = config.printers.len(),
        templates = state.templates.len(),
        "listening on https://{}",
        config.listen
    );
    let handle = axum_server::Handle::new();
    let h = handle.clone();
    tokio::spawn(async move {
        shutdown.await;
        h.graceful_shutdown(Some(std::time::Duration::from_secs(10)));
    });
    axum_server::bind_rustls(config.listen, rustls)
        .handle(handle)
        .serve(app.into_make_service())
        .await?;
    Ok(())
}

fn main() -> Result<()> {
    // TLS for the API uses rustls with the ring provider (no C toolchain
    // needed on musl, armv7 or Windows), as the CLI does.
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let args = Args::parse();

    match args.command {
        Some(Command::NewToken { user }) => {
            let (token, hash) = anoomark_agent::users::new_token();
            println!(
                "token (give this to {user}, it is shown only once):
  {token}
"
            );
            println!(
                "config entry:
[[users]]
name = {user:?}
roles = [\"print\"]
token_sha256 = \"{hash}\""
            );
            return Ok(());
        }
        Some(command @ (Command::Backup | Command::Restore { .. })) => {
            let config = Config::from_toml(
                &std::fs::read_to_string(&args.config)
                    .with_context(|| format!("reading {}", args.config.display()))?,
            )?;
            if let Command::Restore { from } = command {
                for line in backup::restore(&config, &from)? {
                    println!("{line}");
                }
            } else {
                let dir = backup::create(&config, &args.config, "made by hand")?;
                println!("backed up to {}", dir.display());
                println!("Copy it to another machine: a backup on the same disk is lost with it.");
            }
            return Ok(());
        }
        #[cfg(windows)]
        Some(Command::Service { action }) => {
            return match action {
                ServiceAction::Install { name, config } => service::install(&name, &config),
                ServiceAction::Uninstall { name } => service::uninstall(&name),
                ServiceAction::Run { name, config } => service::run(&name, config),
            };
        }
        None => {}
    }

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .context("building tokio runtime")?;

    runtime.block_on(serve(args.config, async {
        let _ = tokio::signal::ctrl_c().await;
        tracing::info!("shutting down; queued jobs stay in the spool");
    }))
}

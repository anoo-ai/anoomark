// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2026 ANOO Intelligence, LLC

//! `anoomark-agent` binary.

use std::path::PathBuf;

use anoomark_agent::{api, build, config::Config};
use anyhow::{Context, Result};
use clap::Parser;

/// AnooMark edge agent: print queue, printer status and ERP connectors.
#[derive(Parser)]
#[command(name = "anoomark-agent", version, about)]
struct Args {
    /// Configuration file.
    #[arg(short, long, default_value = "agent.toml")]
    config: PathBuf,
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();
    let args = Args::parse();
    let text = std::fs::read_to_string(&args.config)
        .with_context(|| format!("reading {}", args.config.display()))?;
    let config = Config::from_toml(&text)?;

    let secret = std::env::var(&config.auth_secret_env)
        .ok()
        .filter(|s| !s.is_empty());
    if secret.is_none() {
        anyhow::ensure!(
            config.listen.ip().is_loopback(),
            "refusing to listen on {} without an API secret: set the {} environment variable",
            config.listen,
            config.auth_secret_env
        );
        tracing::warn!(
            "no API secret set ({}); accepting unauthenticated requests on loopback only",
            config.auth_secret_env
        );
    }

    let state = build(&config, secret)?;
    tracing::info!(
        printers = config.printers.len(),
        templates = state.templates.len(),
        "listening on http://{}",
        config.listen
    );
    let listener = tokio::net::TcpListener::bind(config.listen).await?;
    axum::serve(listener, api::router(state))
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
            tracing::info!("shutting down; queued jobs stay in the spool");
        })
        .await?;
    Ok(())
}

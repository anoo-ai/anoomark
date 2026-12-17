// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2026 ANOO Intelligence, LLC

//! Fleet view: this agent and the other agents listed under `[[fleet]]`,
//! with each site's printers. See `docs/fleet.md`.

use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::queue::Queue;

/// Another agent to include in the fleet view.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FleetPeer {
    /// Base URL of the other agent, e.g. `https://plant9.example:8443`.
    pub url: String,
    /// Environment variable holding a token for that agent (any role).
    #[serde(default)]
    pub token_env: Option<String>,
    /// File holding a token for that agent, instead of `token_env`.
    #[serde(default)]
    pub token_file: Option<PathBuf>,
}

/// One printer in the fleet view.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PrinterSummary {
    /// Printer name.
    pub name: String,
    /// `online`, `offline`, `error` or `unknown`.
    pub state: String,
    /// Problems the printer reports.
    #[serde(default)]
    pub problems: Vec<String>,
    /// Jobs waiting.
    pub queued: usize,
    /// Last successful print, milliseconds since the Unix epoch.
    #[serde(default)]
    pub last_success_ms: Option<u64>,
}

/// One agent in the fleet view, as `GET /v1/site` reports it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SiteSummary {
    /// The agent's `site` name.
    pub site: String,
    /// Agent version.
    pub version: String,
    /// `primary` or `standby` once failover is configured, else `agent`.
    pub role: String,
    /// Its printers.
    pub printers: Vec<PrinterSummary>,
}

/// A fleet entry: a site, or a peer that could not be reached.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FleetEntry {
    /// Site name (the peer's URL when it could not be reached).
    pub site: String,
    /// Peer URL; `None` for this agent.
    pub url: Option<String>,
    /// Whether the agent answered.
    pub reachable: bool,
    /// Why it did not.
    pub error: Option<String>,
    /// Agent version.
    pub version: Option<String>,
    /// Agent role.
    pub role: Option<String>,
    /// Printers.
    pub printers: Vec<PrinterSummary>,
}

/// This agent's own summary.
pub fn local_summary(site: &str, role: &str, queue: &Queue) -> SiteSummary {
    SiteSummary {
        site: site.to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        role: role.to_string(),
        printers: queue
            .printers()
            .into_iter()
            .map(|(c, s)| PrinterSummary {
                name: c.name,
                state: s.state.to_string(),
                problems: s.problems.iter().map(|p| p.to_string()).collect(),
                queued: s.queued,
                last_success_ms: s.last_success_ms,
            })
            .collect(),
    }
}

impl FleetPeer {
    fn token(&self) -> Option<String> {
        let t = match (&self.token_file, &self.token_env) {
            (Some(f), _) => std::fs::read_to_string(f).ok(),
            (None, Some(v)) => std::env::var(v).ok(),
            (None, None) => None,
        }?;
        Some(t.trim().to_string()).filter(|t| !t.is_empty())
    }

    /// Ask the peer for its summary (blocking; call from a blocking task).
    pub fn fetch(&self, timeout: Duration) -> Result<SiteSummary, String> {
        let url = format!("{}/v1/site", self.url.trim_end_matches('/'));
        let mut req = ureq::get(&url);
        if let Some(t) = self.token() {
            req = req.header("Authorization", &format!("Bearer {t}"));
        }
        let mut resp = req
            .config()
            .timeout_global(Some(timeout))
            .http_status_as_error(false)
            .build()
            .call()
            .map_err(|e| e.to_string())?;
        let status = resp.status();
        if !status.is_success() {
            return Err(format!("HTTP {status}"));
        }
        resp.body_mut()
            .with_config()
            .limit(1024 * 1024)
            .read_json::<SiteSummary>()
            .map_err(|e| format!("unexpected answer: {e}"))
    }
}

impl FleetEntry {
    /// An entry for a site that answered.
    pub fn from_summary(s: SiteSummary, url: Option<String>) -> Self {
        Self {
            site: s.site,
            url,
            reachable: true,
            error: None,
            version: Some(s.version),
            role: Some(s.role),
            printers: s.printers,
        }
    }

    /// An entry for a peer that did not answer.
    pub fn unreachable(url: &str, error: String) -> Self {
        Self {
            site: url.to_string(),
            url: Some(url.to_string()),
            reachable: false,
            error: Some(error),
            version: None,
            role: None,
            printers: Vec::new(),
        }
    }
}

/// Check peer URLs at start-up.
pub fn validate(peers: &[FleetPeer]) -> anyhow::Result<()> {
    for p in peers {
        anyhow::ensure!(
            p.url.starts_with("https://") || p.url.starts_with("http://"),
            "fleet peer `{}`: url must start with https:// or http://",
            p.url
        );
        if p.url.starts_with("http://") {
            tracing::warn!(peer = %p.url, "fleet peer over plain HTTP: its token crosses the network unencrypted");
        }
    }
    Ok(())
}

/// Summaries of this agent and every peer, peers asked in parallel.
pub async fn collect(local: SiteSummary, peers: &[FleetPeer]) -> Vec<FleetEntry> {
    let mut out = vec![FleetEntry::from_summary(local, None)];
    let tasks: Vec<_> = peers
        .iter()
        .cloned()
        .map(|p| {
            tokio::task::spawn_blocking(move || {
                let r = p.fetch(Duration::from_secs(5));
                (p.url, r)
            })
        })
        .collect();
    for t in tasks {
        match t.await {
            Ok((url, Ok(s))) => out.push(FleetEntry::from_summary(s, Some(url))),
            Ok((url, Err(e))) => out.push(FleetEntry::unreachable(&url, e)),
            Err(e) => tracing::warn!("fleet fetch task failed: {e}"),
        }
    }
    out
}

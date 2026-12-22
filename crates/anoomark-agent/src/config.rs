// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2026 ANOO Intelligence, LLC

//! Agent configuration, loaded from TOML.

use std::net::SocketAddr;
use std::path::PathBuf;

use serde::Deserialize;

/// Top-level agent configuration.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    /// Address the HTTP API listens on.
    #[serde(default = "default_listen")]
    pub listen: SocketAddr,
    /// Directory where queued jobs are persisted until printed.
    #[serde(default = "default_spool")]
    pub spool_dir: PathBuf,
    /// Directory of `*.json` label templates, addressed by file stem.
    #[serde(default)]
    pub templates_dir: Option<PathBuf>,
    /// Name of the environment variable that holds the API secret. Callers
    /// send it as `Authorization: Bearer <secret>`. The secret itself never
    /// goes in the config file.
    #[serde(default = "default_secret_env")]
    pub auth_secret_env: String,
    /// File holding the API secret instead of an environment variable,
    /// e.g. for a Windows service. Takes precedence over `auth_secret_env`.
    /// Restrict who can read it.
    #[serde(default)]
    pub auth_secret_file: Option<PathBuf>,
    /// Give up on a job after this many failed attempts (0 = retry forever),
    /// but never before it has waited `give_up_after_mins`: a printer or
    /// network outage must not throw away labels.
    #[serde(default = "default_max_attempts")]
    pub max_attempts: u32,
    /// Minutes a job keeps retrying, from when it was accepted, before
    /// `max_attempts` can fail it (0 = `max_attempts` alone decides).
    #[serde(default = "default_give_up_after_mins")]
    pub give_up_after_mins: u64,
    /// Seconds between printer status checks while a printer is idle
    /// (0 = only check before each job).
    #[serde(default = "default_status_interval")]
    pub status_interval_secs: u64,
    /// HTTPS for the API. Without it the API is plain HTTP; put it behind a
    /// TLS-terminating tunnel or proxy, or keep it on loopback.
    #[serde(default)]
    pub tls: Option<TlsConfig>,
    /// Append-only, hash-chained audit log (JSON Lines): one record per
    /// accepted, printed or failed job. Never edit it by hand; check it
    /// with `GET /v1/audit/verify`.
    #[serde(default = "default_audit_file")]
    pub audit_file: PathBuf,
    /// Directory of versioned templates with approvals, managed through
    /// `/v1/templates`. Never edit it by hand.
    #[serde(default = "default_template_store")]
    pub template_store: PathBuf,
    /// Where backups go: one the first time a new version starts on
    /// existing data, and any made with `anoomark-agent backup`.
    #[serde(default = "default_backup_dir")]
    pub backup_dir: PathBuf,
    /// API users, each with roles and the SHA-256 of their token. With
    /// users configured, every request is made as a named user, which the
    /// audit log records and the four-eyes approval rule needs.
    #[serde(default)]
    pub users: Vec<crate::users::UserConfig>,
    /// Name of this agent or site, used in alerts and the fleet view.
    #[serde(default = "default_site")]
    pub site: String,
    /// Webhooks to call when a printer errors or goes offline, a job fails
    /// or the audit log stops accepting records.
    #[serde(default)]
    pub alerts: Vec<crate::alerts::AlertConfig>,
    /// A printer must stay in error or offline this long before an alert,
    /// so short blips do not page anyone.
    #[serde(default = "default_alert_grace")]
    pub alert_grace_secs: u64,
    /// Other agents to show in this agent's fleet view (`/fleet`).
    #[serde(default)]
    pub fleet: Vec<crate::fleet::FleetPeer>,
    /// Failover between a primary and a standby agent.
    #[serde(default)]
    pub failover: Option<crate::failover::FailoverConfig>,
    /// Printers this agent drives.
    #[serde(default)]
    pub printers: Vec<PrinterConfig>,
}

/// Certificate and key for serving the API over HTTPS.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TlsConfig {
    /// PEM file with the certificate chain, leaf first.
    pub cert: PathBuf,
    /// PEM file with the private key (PKCS#8, PKCS#1 or SEC1).
    pub key: PathBuf,
}

/// One printer, reachable over a raw TCP port or as a local device.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrinterConfig {
    /// Name used by callers (for D365: the "label print service printer name").
    pub name: String,
    /// `host:port` of a network printer, usually port 9100, or
    /// `device:<path>` for a USB printer: `device:/dev/usb/lp0` on Linux, or
    /// `device:\\localhost\<share name>` for a shared printer on Windows.
    pub address: String,
    /// Resolution in dots per inch, used when compiling templates.
    #[serde(default = "default_dpi")]
    pub dpi: u32,
    /// Ask a network printer for its status (ZPL `~HS`) before each job
    /// and while idle. Jobs wait in the agent's spool, not in the printer's
    /// memory, while the printer reports paper out, head open or paused.
    /// Printers that do not answer are printed to as before.
    #[serde(default = "default_true")]
    pub status_check: bool,
}

fn default_listen() -> SocketAddr {
    SocketAddr::from(([127, 0, 0, 1], 8080))
}
fn default_spool() -> PathBuf {
    PathBuf::from("spool")
}
fn default_site() -> String {
    "agent".into()
}
fn default_alert_grace() -> u64 {
    60
}
fn default_template_store() -> PathBuf {
    PathBuf::from("template-store")
}
fn default_backup_dir() -> PathBuf {
    PathBuf::from("backups")
}
fn default_audit_file() -> PathBuf {
    PathBuf::from("audit.jsonl")
}
fn default_secret_env() -> String {
    "ANOOMARK_SECRET".into()
}
fn default_max_attempts() -> u32 {
    20
}
fn default_give_up_after_mins() -> u64 {
    24 * 60
}
fn default_dpi() -> u32 {
    203
}
fn default_true() -> bool {
    true
}
fn default_status_interval() -> u64 {
    60
}

impl Config {
    /// Parse and validate a TOML configuration.
    pub fn from_toml(s: &str) -> anyhow::Result<Self> {
        let c: Config = toml::from_str(s)?;
        let mut names = std::collections::HashSet::new();
        for p in &c.printers {
            anyhow::ensure!(!p.name.trim().is_empty(), "printer name must not be empty");
            anyhow::ensure!(
                names.insert(p.name.clone()),
                "duplicate printer name `{}`",
                p.name
            );
            anyhow::ensure!(
                p.dpi >= 100 && p.dpi <= 1200,
                "printer `{}`: dpi out of range",
                p.name
            );
            if let Some(path) = p.address.strip_prefix(crate::queue::DEVICE_PREFIX) {
                anyhow::ensure!(
                    !path.trim().is_empty(),
                    "printer `{}`: device path is empty",
                    p.name
                );
            }
        }
        Ok(c)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_example() {
        let c = Config::from_toml(include_str!("../../../examples/agent.toml")).unwrap();
        assert_eq!(c.printers.len(), 1);
        assert_eq!(c.max_attempts, 20);
        assert_eq!(c.give_up_after_mins, 24 * 60);
    }

    #[test]
    fn accepts_device_printers() {
        let s = r#"
            [[printers]]
            name = "USB"
            address = "device:/dev/usb/lp0"
            [[printers]]
            name = "SHARE"
            address = 'device:\\localhost\Zebra'
        "#;
        let c = Config::from_toml(s).unwrap();
        assert_eq!(c.printers[1].address, r"device:\\localhost\Zebra");
        assert!(Config::from_toml("[[printers]]\nname = \"X\"\naddress = \"device:\"").is_err());
    }

    #[test]
    fn rejects_duplicates() {
        let s = r#"
            [[printers]]
            name = "A"
            address = "x:9100"
            [[printers]]
            name = "A"
            address = "y:9100"
        "#;
        assert!(Config::from_toml(s).is_err());
    }
}

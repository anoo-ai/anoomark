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
    /// Give up on a job after this many failed attempts (0 = retry forever).
    #[serde(default = "default_max_attempts")]
    pub max_attempts: u32,
    /// Printers this agent drives.
    #[serde(default)]
    pub printers: Vec<PrinterConfig>,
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
}

fn default_listen() -> SocketAddr {
    SocketAddr::from(([127, 0, 0, 1], 8080))
}
fn default_spool() -> PathBuf {
    PathBuf::from("spool")
}
fn default_secret_env() -> String {
    "ANOOMARK_SECRET".into()
}
fn default_max_attempts() -> u32 {
    20
}
fn default_dpi() -> u32 {
    203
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

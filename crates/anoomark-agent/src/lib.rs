// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2026 ANOO Intelligence, LLC

//! # anoomark-agent
//!
//! The AnooMark edge agent runs next to the printers, on a small PC, VM or
//! gateway at each site. It exposes an HTTP API, persists every accepted
//! job before acknowledging it, and delivers jobs to printers in order with
//! retries, so printing keeps working through printer and network outages.
//!
//! Connectors translate ERP requests into jobs. The first one is the
//! Dynamics 365 Supply Chain Management external label service
//! ([`anoomark_d365`]).

pub mod alerts;
pub mod api;
pub mod audit;
pub mod backup;
pub mod config;
pub mod failover;
pub mod fleet;
pub mod fsutil;
pub mod job;
pub mod queue;
pub mod spool;
pub mod store;
pub mod users;

use std::collections::HashMap;
use std::sync::Arc;

use anoomark_core::Template;

/// Load every `*.json` template in `dir`, keyed by file stem.
pub fn load_templates(dir: &std::path::Path) -> anyhow::Result<HashMap<String, Template>> {
    let mut out = HashMap::new();
    for entry in std::fs::read_dir(dir)? {
        let p = entry?.path();
        let is_template = p.extension().is_some_and(|e| e == "json")
            && !p.to_string_lossy().ends_with(".data.json");
        if !is_template {
            continue;
        }
        let name = p
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let t = Template::from_json(&std::fs::read_to_string(&p)?)
            .map_err(|e| anyhow::anyhow!("{}: {e}", p.display()))?;
        t.validate()
            .map_err(|e| anyhow::anyhow!("{}: {e}", p.display()))?;
        out.insert(name, t);
    }
    Ok(out)
}

/// Build the application from configuration (starts the printer workers).
pub fn build(
    config: &config::Config,
    secret: Option<String>,
) -> anyhow::Result<Arc<api::AppState>> {
    // Everything that can fail on bad configuration comes before the
    // printer workers start.
    let users = users::Users::new(&config.users, secret.as_deref())?;
    let store = store::TemplateStore::open(&config.template_store)
        .map_err(|e| anyhow::anyhow!("{}: {e}", config.template_store.display()))?;
    let templates = match &config.templates_dir {
        Some(d) => load_templates(d)?,
        None => HashMap::new(),
    };
    fleet::validate(&config.fleet)?;
    let failover = config
        .failover
        .clone()
        .map(failover::Failover::new)
        .transpose()?;
    let spool = spool::Spool::open(&config.spool_dir)?;
    let audit = Arc::new(audit::AuditLog::open(&config.audit_file).map_err(|e| {
        anyhow::anyhow!(
            "{}: {e}; the audit log is never repaired automatically",
            config.audit_file.display()
        )
    })?);
    let queue = queue::Queue::start(
        &config.printers,
        spool,
        queue::GiveUp {
            attempts: config.max_attempts,
            after: std::time::Duration::from_secs(config.give_up_after_mins.saturating_mul(60)),
        },
        std::time::Duration::from_secs(config.status_interval_secs),
        audit,
        alerts::Alerter::start(
            config.alerts.clone(),
            config.site.clone(),
            Arc::new(alerts::HttpSender),
            std::time::Duration::from_secs(config.alert_grace_secs),
        ),
        // A failover primary waits to hear which jobs its standby printed.
        failover
            .as_ref()
            .is_some_and(|f| f.role() == failover::PairRole::Primary),
    )?;
    if let Some(f) = &failover {
        failover::start(f.clone(), queue.clone());
    }
    Ok(Arc::new(api::AppState {
        queue,
        templates,
        store,
        users,
        site: config.site.clone(),
        fleet: config.fleet.clone(),
        failover: failover.clone(),
    }))
}

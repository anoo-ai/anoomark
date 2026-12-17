// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2026 ANOO Intelligence, LLC

//! Print jobs.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Where a job is in its life.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobState {
    /// Waiting for its printer.
    Queued,
    /// Being sent now.
    Printing,
    /// Last attempt failed; will retry.
    Retrying,
    /// Delivered to the printer.
    Done,
    /// Gave up after `max_attempts`.
    Failed,
}

/// Where a job came from, for the audit trail.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// The agent's own `/v1/jobs` API.
    Api,
    /// The D365 external label service connector.
    D365,
}

/// A unit of work for one printer.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Job {
    /// Unique id.
    pub id: Uuid,
    /// Target printer name.
    pub printer: String,
    /// Printer-ready payload (ZPL), copies already expanded.
    pub payload: String,
    /// Origin of the request.
    pub source: Source,
    /// Template used, if the job was compiled from one.
    #[serde(default)]
    pub template: Option<String>,
    /// Creation time, milliseconds since the Unix epoch.
    pub created_ms: u64,
    /// State.
    pub state: JobState,
    /// Attempts made so far.
    pub attempts: u32,
    /// Most recent error.
    #[serde(default)]
    pub last_error: Option<String>,
    /// Who asked for the job (the API user), for the audit trail.
    #[serde(default)]
    pub actor: Option<String>,
    /// Template version used, if the job was compiled from a versioned template.
    #[serde(default)]
    pub template_version: Option<u32>,
    /// Number of copies in `payload` (0 for jobs spooled by versions that
    /// did not record it).
    #[serde(default)]
    pub copies: u32,
    /// Lowercase hex SHA-256 of one copy of the label, for the audit trail.
    #[serde(default)]
    pub content_sha256: Option<String>,
}

/// Milliseconds since the Unix epoch.
pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

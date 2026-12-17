// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2026 ANOO Intelligence, LLC

//! Failover between two agents at a site: a primary that prints, and a
//! standby that keeps a copy of every job the primary has not finished.
//!
//! The primary sends each accepted job to the standby, and every
//! `heartbeat_secs` tells it which jobs have finished. If the standby hears
//! nothing for `takeover_after_secs`, it takes over: it audits and prints
//! the copies it holds, and starts answering `/healthz`, so a load
//! balancer or DNS health check sends new requests to it. When the primary
//! comes back it learns that the standby is active, drops the jobs the
//! standby took over, and stays passive until an administrator releases
//! the standby (`POST /v1/failover/release`). See `docs/failover.md`.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::job::{now_ms, Job};
use crate::queue::Queue;
use crate::spool::Spool;

/// This agent's part in a failover pair.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PairRole {
    /// Prints, and replicates jobs to the standby.
    Primary,
    /// Holds copies, and takes over if the primary goes silent.
    Standby,
}

/// `[failover]` in the configuration.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FailoverConfig {
    /// This agent's part.
    pub role: PairRole,
    /// Primary only: base URL of the standby agent.
    #[serde(default)]
    pub peer: Option<String>,
    /// Primary only: file with a token of a standby user that has the
    /// `replicate` role.
    #[serde(default)]
    pub peer_token_file: Option<PathBuf>,
    /// Primary only: environment variable with that token instead.
    #[serde(default)]
    pub peer_token_env: Option<String>,
    /// Seconds between heartbeats from the primary.
    #[serde(default = "default_heartbeat")]
    pub heartbeat_secs: u64,
    /// Standby only: take over after this long without a heartbeat.
    #[serde(default = "default_takeover")]
    pub takeover_after_secs: u64,
    /// Standby only: where job copies are kept.
    #[serde(default = "default_replica_dir")]
    pub replica_dir: PathBuf,
}

fn default_heartbeat() -> u64 {
    2
}
fn default_takeover() -> u64 {
    30
}
fn default_replica_dir() -> PathBuf {
    PathBuf::from("replica")
}

impl FailoverConfig {
    /// Check the configuration.
    pub fn validate(&self) -> anyhow::Result<()> {
        anyhow::ensure!(
            self.heartbeat_secs >= 1,
            "failover heartbeat_secs must be at least 1"
        );
        if self.role == PairRole::Primary {
            let peer = self.peer.as_deref().ok_or_else(|| {
                anyhow::anyhow!("failover primary needs `peer`, the standby's URL")
            })?;
            anyhow::ensure!(
                peer.starts_with("https://") || peer.starts_with("http://"),
                "failover peer must start with https:// or http://"
            );
        } else {
            anyhow::ensure!(
                self.takeover_after_secs >= 3 * self.heartbeat_secs.max(1),
                "takeover_after_secs must be at least three heartbeats"
            );
        }
        Ok(())
    }
}

/// Whether this agent accepts and prints new jobs right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// Accepts jobs; `/healthz` answers 200.
    Active,
    /// Refuses new jobs; `/healthz` answers 503.
    Passive,
}

/// What the standby answers to a heartbeat.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HeartbeatReply {
    /// `active` once the standby has taken over.
    pub mode: String,
    /// Jobs the standby took over; the primary must not print them.
    #[serde(default)]
    pub taken_over: Vec<Uuid>,
}

/// Body of a heartbeat.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Heartbeat {
    /// Jobs finished on the primary since the last heartbeat.
    #[serde(default)]
    pub done: Vec<Uuid>,
}

struct Inner {
    mode: Mode,
    /// Standby: when the last heartbeat arrived.
    last_heartbeat: Instant,
    /// Standby: jobs taken over in the current active period.
    taken_over: Vec<Uuid>,
    /// Primary: accepted jobs the standby has not confirmed yet.
    unacked: Vec<Job>,
    /// Primary: whether the standby has answered since start-up.
    heard: bool,
    /// When the mode last changed, ms since the epoch.
    since_ms: u64,
}

/// The failover state of this agent.
pub struct Failover {
    cfg: FailoverConfig,
    inner: Mutex<Inner>,
    /// Standby: job copies.
    replicas: Option<Spool>,
}

/// Largest job copy accepted from the primary.
pub const MAX_REPLICA: usize = crate::api::MAX_JOB + 1024 * 1024;

impl Failover {
    /// Set up; the primary starts passive until it has asked the standby
    /// whether it took over, the standby starts passive.
    pub fn new(cfg: FailoverConfig) -> anyhow::Result<Arc<Self>> {
        cfg.validate()?;
        let replicas = match cfg.role {
            PairRole::Standby => Some(Spool::open(&cfg.replica_dir)?),
            PairRole::Primary => None,
        };
        Ok(Arc::new(Self {
            cfg,
            inner: Mutex::new(Inner {
                mode: Mode::Passive,
                last_heartbeat: Instant::now(),
                taken_over: Vec::new(),
                unacked: Vec::new(),
                heard: false,
                since_ms: now_ms(),
            }),
            replicas,
        }))
    }

    /// This agent's part.
    pub fn role(&self) -> PairRole {
        self.cfg.role
    }

    /// Whether this agent accepts new jobs.
    pub fn mode(&self) -> Mode {
        self.inner.lock().unwrap().mode
    }

    fn set_mode(&self, inner: &mut Inner, mode: Mode, why: &str) {
        if inner.mode != mode {
            tracing::warn!(?mode, "failover: {why}");
            inner.mode = mode;
            inner.since_ms = now_ms();
        }
    }

    /// A label for the fleet view, e.g. `primary (active)`.
    pub fn describe(&self) -> String {
        let role = match self.cfg.role {
            PairRole::Primary => "primary",
            PairRole::Standby => "standby",
        };
        let mode = match self.mode() {
            Mode::Active => "active",
            Mode::Passive => "passive",
        };
        format!("{role} ({mode})")
    }

    /// Status for `GET /v1/failover`.
    pub fn status(&self) -> serde_json::Value {
        let i = self.inner.lock().unwrap();
        serde_json::json!({
            "role": self.cfg.role,
            "mode": i.mode,
            "since_ms": i.since_ms,
            "unreplicated_jobs": i.unacked.len(),
            "taken_over": i.taken_over.len(),
            "seconds_since_heartbeat": (self.cfg.role == PairRole::Standby)
                .then(|| i.last_heartbeat.elapsed().as_secs()),
        })
    }

    fn token(&self) -> Option<String> {
        let t = match (&self.cfg.peer_token_file, &self.cfg.peer_token_env) {
            (Some(f), _) => std::fs::read_to_string(f).ok(),
            (None, Some(v)) => std::env::var(v).ok(),
            (None, None) => None,
        }?;
        Some(t.trim().to_string()).filter(|t| !t.is_empty())
    }

    fn post<T: Serialize>(
        &self,
        path: &str,
        body: &T,
        timeout: Duration,
    ) -> Result<String, String> {
        let peer = self.cfg.peer.as_deref().unwrap_or_default();
        let url = format!("{}{path}", peer.trim_end_matches('/'));
        let body = serde_json::to_string(body).map_err(|e| e.to_string())?;
        let mut req = ureq::post(&url).header("Content-Type", "application/json");
        if let Some(t) = self.token() {
            req = req.header("Authorization", &format!("Bearer {t}"));
        }
        let mut resp = req
            .config()
            .timeout_global(Some(timeout))
            .http_status_as_error(false)
            .build()
            .send(&body)
            .map_err(|e| e.to_string())?;
        let status = resp.status();
        let text = resp
            .body_mut()
            .with_config()
            .limit(1024 * 1024)
            .read_to_string()
            .map_err(|e| e.to_string())?;
        if status.is_success() {
            Ok(text)
        } else {
            Err(format!("standby answered HTTP {status}: {text}"))
        }
    }

    // ---- primary ----

    /// Primary: send a newly accepted job to the standby now (blocking,
    /// short timeout); if that fails it is retried with each heartbeat.
    pub fn replicate_now(&self, job: &Job) {
        if self.cfg.role != PairRole::Primary {
            return;
        }
        if let Err(e) = self.post("/v1/replica/jobs", job, Duration::from_secs(2)) {
            tracing::warn!(job = %job.id, "failover: could not copy job to the standby yet: {e}");
            self.inner.lock().unwrap().unacked.push(job.clone());
        }
    }

    /// Primary: one heartbeat round. Sends unconfirmed jobs and finished
    /// ids, and acts on the answer.
    pub fn primary_round(&self, queue: &Queue) {
        let unacked = std::mem::take(&mut self.inner.lock().unwrap().unacked);
        let mut still = Vec::new();
        for job in unacked {
            // A job that finished meanwhile needs no copy.
            if queue.job(job.id).is_some_and(|j| {
                matches!(
                    j.state,
                    crate::job::JobState::Done | crate::job::JobState::Failed
                )
            }) {
                continue;
            }
            if self
                .post("/v1/replica/jobs", &job, Duration::from_secs(5))
                .is_err()
            {
                still.push(job);
            }
        }
        let done = queue.take_finished();
        let reply = self
            .post(
                "/v1/replica/heartbeat",
                &Heartbeat { done: done.clone() },
                Duration::from_secs(5),
            )
            .and_then(|t| serde_json::from_str::<HeartbeatReply>(&t).map_err(|e| e.to_string()));
        let mut inner = self.inner.lock().unwrap();
        // Jobs accepted while this round ran stay queued for the next one.
        still.append(&mut inner.unacked);
        inner.unacked = still;
        match reply {
            Ok(r) if r.mode == "active" => {
                drop(inner);
                for id in &r.taken_over {
                    queue.hand_over(*id);
                }
                let mut inner = self.inner.lock().unwrap();
                inner.heard = true;
                self.set_mode(
                    &mut inner,
                    Mode::Passive,
                    "the standby has taken over; refusing new jobs",
                );
            }
            Ok(_) => {
                inner.heard = true;
                self.set_mode(
                    &mut inner,
                    Mode::Active,
                    "the standby is standing by; accepting jobs",
                );
            }
            Err(e) => {
                queue.untake_finished(done);
                // Without an answer since start-up, the standby may be
                // down too: print rather than refuse everything.
                if !inner.heard {
                    inner.heard = true;
                    self.set_mode(
                        &mut inner,
                        Mode::Active,
                        "standby not reachable at start-up; accepting jobs without a standby",
                    );
                }
                tracing::warn!("failover: heartbeat to the standby failed: {e}");
            }
        }
    }

    /// Primary: copy every pending job, e.g. at start-up.
    pub fn replicate_pending(&self, queue: &Queue) {
        let mut inner = self.inner.lock().unwrap();
        let known: HashSet<Uuid> = inner.unacked.iter().map(|j| j.id).collect();
        for j in queue.pending() {
            if !known.contains(&j.id) {
                inner.unacked.push(j);
            }
        }
    }

    // ---- standby ----

    /// Standby: store a job copy.
    pub fn store_replica(&self, job: &Job) -> std::io::Result<()> {
        match &self.replicas {
            Some(r) => r.save(job),
            None => Err(std::io::Error::other("this agent is not a standby")),
        }
    }

    /// Standby: a heartbeat arrived.
    pub fn heartbeat(&self, hb: &Heartbeat) -> HeartbeatReply {
        let mut inner = self.inner.lock().unwrap();
        inner.last_heartbeat = Instant::now();
        if inner.mode == Mode::Active {
            return HeartbeatReply {
                mode: "active".into(),
                taken_over: inner.taken_over.clone(),
            };
        }
        drop(inner);
        if let Some(r) = &self.replicas {
            for id in &hb.done {
                let _ = r.remove_id(*id);
            }
        }
        HeartbeatReply {
            mode: "standby".into(),
            taken_over: Vec::new(),
        }
    }

    /// Standby: take over if the primary has been silent too long.
    /// Returns the number of jobs taken over, if it took over.
    pub fn standby_round(&self, queue: &Queue) -> Option<usize> {
        let silent = {
            let i = self.inner.lock().unwrap();
            i.mode == Mode::Passive
                && i.last_heartbeat.elapsed() >= Duration::from_secs(self.cfg.takeover_after_secs)
        };
        if !silent {
            return None;
        }
        let replicas = self.replicas.as_ref()?;
        let jobs = replicas.load().unwrap_or_else(|e| {
            tracing::error!("failover: could not read job copies: {e}");
            Vec::new()
        });
        let mut taken = Vec::new();
        for job in jobs {
            let id = job.id;
            match queue.adopt(job.clone()) {
                Ok(_) => {
                    let _ = replicas.remove(&job);
                    taken.push(id);
                }
                Err(e) => {
                    tracing::error!(job = %id, "failover: could not take over job, its copy stays in the replica folder: {e}")
                }
            }
        }
        let n = taken.len();
        let mut i = self.inner.lock().unwrap();
        i.taken_over = taken;
        self.set_mode(
            &mut i,
            Mode::Active,
            "no heartbeat from the primary; taking over",
        );
        Some(n)
    }

    /// Standby: hand printing back to the primary. Refused while jobs it
    /// took over or accepted are still waiting.
    pub fn release(&self, queue: &Queue) -> Result<(), String> {
        if self.cfg.role != PairRole::Standby {
            return Err("only a standby can be released".into());
        }
        let waiting = queue.pending().len();
        if waiting > 0 {
            return Err(format!(
                "{waiting} job(s) still waiting here; release once they have printed"
            ));
        }
        let mut i = self.inner.lock().unwrap();
        i.taken_over.clear();
        i.last_heartbeat = Instant::now();
        self.set_mode(&mut i, Mode::Passive, "released; standing by again");
        Ok(())
    }
}

/// Run the heartbeat (primary) or watchdog (standby) loop.
pub fn start(failover: Arc<Failover>, queue: Arc<Queue>) {
    if failover.role() == PairRole::Primary {
        queue.track_finished();
    }
    let period = Duration::from_secs(match failover.role() {
        PairRole::Primary => failover.cfg.heartbeat_secs,
        PairRole::Standby => 1,
    });
    if failover.role() == PairRole::Primary {
        failover.replicate_pending(&queue);
    }
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(period);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tick.tick().await;
            let (f, q) = (failover.clone(), queue.clone());
            let r = tokio::task::spawn_blocking(move || match f.role() {
                PairRole::Primary => {
                    f.primary_round(&q);
                    None
                }
                PairRole::Standby => f.standby_round(&q),
            })
            .await;
            if let Ok(Some(n)) = r {
                tracing::warn!("failover: took over {n} job(s) from the primary");
            }
        }
    });
}

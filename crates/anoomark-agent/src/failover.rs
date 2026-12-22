// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2026 ANOO Intelligence, LLC

//! Failover between two agents at a site: a primary that prints, and a
//! standby that keeps a copy of every job the primary has not finished.
//!
//! The primary sends each accepted job to the standby, and every
//! `heartbeat_secs` tells it which jobs have finished. If the standby,
//! having heard the primary at least once, then hears nothing for
//! `takeover_after_secs`, it reports the primary as silent. With
//! `takeover = "manual"` (the default) an administrator then decides
//! (`POST /v1/failover/takeover`); with `takeover = "automatic"` the
//! standby takes over by itself. Taking over, it audits and prints the
//! copies it holds, and starts answering `/healthz`, so a load balancer or DNS health
//! check sends new requests to it. When the primary comes back it learns
//! that the standby is active, drops the jobs the standby took over, and
//! stays passive until an administrator releases the standby
//! (`POST /v1/failover/release`). See `docs/failover.md`.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::job::{now_ms, Job, JobState};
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

/// How a standby takes over from a silent primary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Takeover {
    /// An administrator takes over with `POST /v1/failover/takeover`. A
    /// primary that is only cut off from the standby, not down, would
    /// otherwise print the same labels as the standby.
    #[default]
    Manual,
    /// The standby takes over by itself after `takeover_after_secs`.
    Automatic,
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
    /// Standby: take over after this long without a heartbeat. Primary:
    /// while passive, take jobs back after the standby has been
    /// unreachable this long.
    #[serde(default = "default_takeover")]
    pub takeover_after_secs: u64,
    /// Standby only: take over by itself, or wait for an administrator.
    #[serde(default)]
    pub takeover: Takeover,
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

/// Give up copying a job to the standby after this many failed tries; it
/// then prints only on the primary.
const MAX_COPY_ATTEMPTS: u32 = 20;
/// Most job copies waiting to be sent; beyond that new jobs are not copied.
const MAX_UNACKED: usize = 10_000;
/// Most finished-job ids in one heartbeat.
const MAX_DONE_PER_HEARTBEAT: usize = 5_000;
/// File in the replica folder that records a takeover across restarts.
const ACTIVE_MARKER: &str = "active.state";

impl FailoverConfig {
    /// Check the configuration.
    pub fn validate(&self) -> anyhow::Result<()> {
        anyhow::ensure!(
            self.heartbeat_secs >= 1,
            "failover heartbeat_secs must be at least 1"
        );
        anyhow::ensure!(
            self.takeover_after_secs >= 3 * self.heartbeat_secs,
            "takeover_after_secs must be at least three heartbeats"
        );
        if self.role == PairRole::Primary {
            let peer = self.peer.as_deref().ok_or_else(|| {
                anyhow::anyhow!("failover primary needs `peer`, the standby's URL")
            })?;
            anyhow::ensure!(
                peer.starts_with("https://") || peer.starts_with("http://"),
                "failover peer must start with https:// or http://"
            );
            if peer.starts_with("http://") {
                tracing::warn!("failover peer over plain HTTP: the replication token and job data cross the network unencrypted");
            }
            anyhow::ensure!(
                self.peer_token_file.is_some() || self.peer_token_env.is_some(),
                "failover primary needs `peer_token_file` or `peer_token_env`"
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

#[derive(Serialize, Deserialize)]
struct Marker {
    taken_over: Vec<Uuid>,
}

struct Inner {
    mode: Mode,
    /// Standby: when the last heartbeat arrived.
    last_heartbeat: Instant,
    /// Standby: a heartbeat arrived since start-up.
    heard_primary: bool,
    /// Standby: warned that it will not take over before hearing the primary.
    warned_unheard: bool,
    /// Standby: reported the primary as silent (manual takeover).
    warned_silent: bool,
    /// Standby: jobs taken over in the current active period.
    taken_over: Vec<Uuid>,
    /// Primary: accepted jobs the standby has not confirmed yet.
    unacked: Vec<Job>,
    /// Primary: failed copy attempts per job.
    attempts: HashMap<Uuid, u32>,
    /// Primary: finished ids not yet delivered.
    done: Vec<Uuid>,
    /// Primary: the standby has answered (or failed to) since start-up.
    contacted: bool,
    /// Primary: the last heartbeat failed.
    peer_down: bool,
    /// Primary: since when the standby has been unreachable.
    unreachable_since: Option<Instant>,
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
    /// Set up. The primary starts passive until it has asked the standby
    /// whether it took over. The standby starts passive, or active if it
    /// had taken over before a restart.
    pub fn new(cfg: FailoverConfig) -> anyhow::Result<Arc<Self>> {
        cfg.validate()?;
        let mut mode = Mode::Passive;
        let mut taken_over = Vec::new();
        let replicas = match cfg.role {
            PairRole::Standby => {
                let spool = Spool::open(&cfg.replica_dir)?;
                let marker = cfg.replica_dir.join(ACTIVE_MARKER);
                if let Ok(text) = std::fs::read_to_string(&marker) {
                    let m: Marker = serde_json::from_str(&text)
                        .map_err(|e| anyhow::anyhow!("{}: {e}", marker.display()))?;
                    tracing::warn!("failover: this standby had taken over before it stopped; staying active until released");
                    mode = Mode::Active;
                    taken_over = m.taken_over;
                }
                Some(spool)
            }
            PairRole::Primary => None,
        };
        let f = Self {
            cfg,
            inner: Mutex::new(Inner {
                mode,
                last_heartbeat: Instant::now(),
                heard_primary: false,
                warned_unheard: false,
                warned_silent: false,
                taken_over,
                unacked: Vec::new(),
                attempts: HashMap::new(),
                done: Vec::new(),
                contacted: false,
                peer_down: false,
                unreachable_since: None,
                since_ms: now_ms(),
            }),
            replicas,
        };
        if f.cfg.role == PairRole::Primary {
            anyhow::ensure!(
                f.token().is_some(),
                "failover: the token for the standby (peer_token_file or peer_token_env) is missing or empty"
            );
        }
        Ok(Arc::new(f))
    }

    /// This agent's part.
    pub fn role(&self) -> PairRole {
        self.cfg.role
    }

    /// Whether this agent accepts new jobs.
    pub fn mode(&self) -> Mode {
        self.inner.lock().unwrap().mode
    }

    fn set_mode(inner: &mut Inner, mode: Mode, why: &str) {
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
            "standby_reachable": (self.cfg.role == PairRole::Primary).then_some(!i.peer_down),
            "heard_primary": (self.cfg.role == PairRole::Standby).then_some(i.heard_primary),
            "seconds_since_heartbeat": (self.cfg.role == PairRole::Standby)
                .then(|| i.last_heartbeat.elapsed().as_secs()),
            "takeover": (self.cfg.role == PairRole::Standby).then_some(self.cfg.takeover),
            "primary_silent": (self.cfg.role == PairRole::Standby)
                .then(|| i.heard_primary && self.silent(&i)),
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
        let token = self
            .token()
            .ok_or("the token for the standby is missing or empty")?;
        let mut resp = ureq::post(&url)
            .header("Content-Type", "application/json")
            .header("Authorization", &format!("Bearer {token}"))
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
        } else if status == 401 || status == 403 {
            Err(format!(
                "the standby refused the token (HTTP {status}); check peer_token_file and the standby's `replicate` user"
            ))
        } else {
            Err(format!("standby answered HTTP {status}: {text}"))
        }
    }

    // ---- primary ----

    /// Primary: send a newly accepted job to the standby now (blocking,
    /// 2-second timeout), unless the standby is known to be down; a job
    /// not copied now is retried by the replication loop.
    pub fn replicate_now(&self, job: &Job) {
        if self.cfg.role != PairRole::Primary {
            return;
        }
        let down = self.inner.lock().unwrap().peer_down;
        if !down {
            match self.post("/v1/replica/jobs", job, Duration::from_secs(2)) {
                Ok(_) => return,
                Err(e) => {
                    tracing::warn!(job = %job.id, "failover: could not copy job to the standby yet: {e}")
                }
            }
        }
        self.queue_copy(job.clone());
    }

    fn queue_copy(&self, job: Job) {
        let mut i = self.inner.lock().unwrap();
        if i.unacked.len() >= MAX_UNACKED {
            tracing::error!(job = %job.id, "failover: too many jobs waiting to be copied; this one prints only on the primary");
            return;
        }
        if !i.unacked.iter().any(|j| j.id == job.id) {
            i.unacked.push(job);
        }
    }

    /// Primary: one heartbeat. Reports finished jobs and acts on the answer.
    pub fn heartbeat_round(&self, queue: &Queue) {
        let done = {
            let mut i = self.inner.lock().unwrap();
            i.done.extend(queue.take_finished());
            let n = i.done.len().min(MAX_DONE_PER_HEARTBEAT);
            i.done.drain(..n).collect::<Vec<_>>()
        };
        let reply = self
            .post(
                "/v1/replica/heartbeat",
                &Heartbeat { done: done.clone() },
                Duration::from_secs(5),
            )
            .and_then(|t| serde_json::from_str::<HeartbeatReply>(&t).map_err(|e| e.to_string()));
        let mut i = self.inner.lock().unwrap();
        let first = !i.contacted;
        i.contacted = true;
        match reply {
            Ok(r) => {
                i.peer_down = false;
                i.unreachable_since = None;
                if r.mode == "active" {
                    Self::set_mode(
                        &mut i,
                        Mode::Passive,
                        "the standby has taken over; refusing new jobs",
                    );
                    drop(i);
                    let taken: HashSet<Uuid> = r.taken_over.into_iter().collect();
                    if queue.holding() {
                        queue.resume_held(&taken);
                    } else {
                        for id in &taken {
                            queue.hand_over(*id);
                        }
                    }
                } else {
                    let was_passive = i.mode == Mode::Passive;
                    Self::set_mode(
                        &mut i,
                        Mode::Active,
                        "the standby is standing by; accepting jobs",
                    );
                    drop(i);
                    queue.resume_held(&HashSet::new());
                    if was_passive {
                        // At start-up or back from a takeover: copy what
                        // is waiting here.
                        self.replicate_pending(queue);
                    }
                }
            }
            Err(e) => {
                i.done.splice(0..0, done);
                if !i.peer_down {
                    tracing::warn!("failover: heartbeat to the standby failed: {e}");
                }
                i.peer_down = true;
                let since = *i.unreachable_since.get_or_insert_with(Instant::now);
                let lost = since.elapsed() >= Duration::from_secs(self.cfg.takeover_after_secs);
                if first || (i.mode == Mode::Passive && lost) {
                    // Without its standby the site still needs to print.
                    Self::set_mode(
                        &mut i,
                        Mode::Active,
                        "the standby is not reachable; accepting jobs without a standby",
                    );
                    drop(i);
                    queue.resume_held(&HashSet::new());
                    self.replicate_pending(queue);
                }
            }
        }
    }

    /// Primary: send job copies the standby has not confirmed.
    pub fn replication_round(&self, queue: &Queue) {
        let jobs = {
            let i = self.inner.lock().unwrap();
            if i.peer_down {
                return;
            }
            i.unacked.clone()
        };
        for job in jobs {
            let finished = queue
                .job(job.id)
                .is_none_or(|j| matches!(j.state, JobState::Done | JobState::Failed));
            let outcome = if finished {
                Ok(())
            } else {
                self.post("/v1/replica/jobs", &job, Duration::from_secs(5))
                    .map(|_| ())
            };
            let mut i = self.inner.lock().unwrap();
            match outcome {
                Ok(()) => {
                    i.unacked.retain(|j| j.id != job.id);
                    i.attempts.remove(&job.id);
                    if finished {
                        // A copy may have arrived on an earlier, timed-out
                        // try: make sure the standby deletes it.
                        i.done.push(job.id);
                    }
                }
                Err(e) => {
                    let n = i.attempts.entry(job.id).or_insert(0);
                    *n += 1;
                    if *n >= MAX_COPY_ATTEMPTS {
                        tracing::error!(job = %job.id, "failover: gave up copying this job to the standby: {e}; it prints only on the primary");
                        i.unacked.retain(|j| j.id != job.id);
                        i.attempts.remove(&job.id);
                    }
                    if i.peer_down {
                        break;
                    }
                }
            }
        }
    }

    /// Primary: copy every pending job, e.g. at start-up.
    pub fn replicate_pending(&self, queue: &Queue) {
        for j in queue.pending() {
            self.queue_copy(j);
        }
    }

    // ---- standby ----

    /// Standby: store a job copy. Refused while active: the primary should
    /// not be taking jobs then.
    pub fn store_replica(&self, job: &Job) -> Result<(), String> {
        let Some(r) = &self.replicas else {
            return Err("this agent is not a standby".into());
        };
        if self.mode() == Mode::Active {
            return Err(
                "this standby has taken over; it does not take copies until released".into(),
            );
        }
        r.save(job).map_err(|e| e.to_string())
    }

    /// Standby: a heartbeat arrived.
    pub fn heartbeat(&self, hb: &Heartbeat) -> HeartbeatReply {
        if let Some(r) = &self.replicas {
            for id in &hb.done {
                let _ = r.remove_id(*id);
            }
        }
        let mut inner = self.inner.lock().unwrap();
        inner.last_heartbeat = Instant::now();
        inner.heard_primary = true;
        if inner.warned_silent {
            inner.warned_silent = false;
            tracing::info!("failover: the primary is sending heartbeats again");
        }
        if inner.mode == Mode::Active {
            HeartbeatReply {
                mode: "active".into(),
                taken_over: inner.taken_over.clone(),
            }
        } else {
            HeartbeatReply {
                mode: "standby".into(),
                taken_over: Vec::new(),
            }
        }
    }

    fn silent(&self, i: &Inner) -> bool {
        i.last_heartbeat.elapsed() >= Duration::from_secs(self.cfg.takeover_after_secs)
    }

    /// Standby: when the primary, once heard, has been silent too long,
    /// take over (automatic) or report it (manual). Returns the number of
    /// jobs taken over, if it took over.
    pub fn standby_round(&self, queue: &Queue) -> Option<usize> {
        {
            let mut i = self.inner.lock().unwrap();
            if i.mode != Mode::Passive || !self.silent(&i) {
                return None;
            }
            if !i.heard_primary {
                // A standby that has never heard its primary (wrong token,
                // wrong address, or both started at once) must not take
                // over a primary that is printing.
                if !i.warned_unheard {
                    i.warned_unheard = true;
                    tracing::error!("failover: no heartbeat from the primary since this standby started; it will not take over until it has heard the primary once. Check the primary's peer and token.");
                }
                return None;
            }
            if self.cfg.takeover == Takeover::Manual {
                if !i.warned_silent {
                    i.warned_silent = true;
                    tracing::error!(
                        "failover: no heartbeat from the primary for {}s. If it is down, take over with POST /v1/failover/takeover; if it is only cut off from this standby, taking over would print its labels twice.",
                        i.last_heartbeat.elapsed().as_secs()
                    );
                }
                return None;
            }
        }
        Some(self.take_over_now(queue))
    }

    /// Standby: an administrator takes over. Refused while the primary is
    /// still sending heartbeats (or was never heard), unless `force`.
    pub fn take_over(&self, queue: &Queue, force: bool) -> Result<usize, String> {
        if self.cfg.role != PairRole::Standby {
            return Err("only a standby can take over".into());
        }
        {
            let i = self.inner.lock().unwrap();
            if i.mode == Mode::Active {
                return Err("this standby has already taken over".into());
            }
            if !force && !(i.heard_primary && self.silent(&i)) {
                return Err(if i.heard_primary {
                    format!(
                        "the primary sent a heartbeat {}s ago and may still be printing; take over with ?force=true only once it is stopped",
                        i.last_heartbeat.elapsed().as_secs()
                    )
                } else {
                    "this standby has not heard the primary since it started; take over with ?force=true only once the primary is stopped".into()
                });
            }
        }
        Ok(self.take_over_now(queue))
    }

    fn take_over_now(&self, queue: &Queue) -> usize {
        let Some(replicas) = self.replicas.as_ref() else {
            return 0;
        };
        // Active first: no more copies are stored while the copies held
        // are being taken over.
        {
            let mut i = self.inner.lock().unwrap();
            Self::set_mode(
                &mut i,
                Mode::Active,
                "no heartbeat from the primary; taking over",
            );
        }
        let jobs = replicas.load().map(|(jobs, _)| jobs).unwrap_or_else(|e| {
            tracing::error!("failover: could not read job copies: {e}");
            Vec::new()
        });
        // Record the takeover before any copy can print, so a standby that
        // stops mid-takeover still reports these jobs as taken when it
        // restarts, and the primary does not print them again.
        let planned: Vec<Uuid> = jobs.iter().map(|j| j.id).collect();
        self.write_marker(&planned);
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
        if n != planned.len() {
            self.write_marker(&taken);
        }
        self.inner.lock().unwrap().taken_over = taken;
        n
    }

    /// Remember a takeover across a restart, so a restarted standby does
    /// not quietly hand printing back.
    fn write_marker(&self, taken: &[Uuid]) {
        let marker = self.cfg.replica_dir.join(ACTIVE_MARKER);
        let body = serde_json::to_vec(&Marker {
            taken_over: taken.to_vec(),
        })
        .unwrap_or_default();
        if let Err(e) = crate::fsutil::write_atomic(&marker, &body) {
            tracing::error!("failover: could not record the takeover on disk: {e}");
        }
    }

    /// Standby: hand printing back to the primary. Refused while jobs are
    /// still waiting here, unless `force` (they then keep printing here).
    pub fn release(&self, queue: &Queue, force: bool) -> Result<(), String> {
        if self.cfg.role != PairRole::Standby {
            return Err("only a standby can be released".into());
        }
        let waiting = queue.pending().len();
        if waiting > 0 && !force {
            return Err(format!(
                "{waiting} job(s) still waiting here; release once they have printed, or with ?force=true to let them finish here"
            ));
        }
        let marker = self.cfg.replica_dir.join(ACTIVE_MARKER);
        if let Err(e) = std::fs::remove_file(&marker) {
            if e.kind() != std::io::ErrorKind::NotFound {
                return Err(format!("could not remove {}: {e}", marker.display()));
            }
        }
        let mut i = self.inner.lock().unwrap();
        i.taken_over.clear();
        i.last_heartbeat = Instant::now();
        Self::set_mode(&mut i, Mode::Passive, "released; standing by again");
        Ok(())
    }
}

/// Run the heartbeat and replication loops (primary) or the watchdog
/// (standby).
pub fn start(failover: Arc<Failover>, queue: Arc<Queue>) {
    let every = |secs: u64| {
        let mut t = tokio::time::interval(Duration::from_secs(secs));
        t.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        t
    };
    match failover.role() {
        PairRole::Primary => {
            queue.track_finished();
            // Heartbeats and copies run separately, so slow copies never
            // delay a heartbeat and make the standby take over.
            let (f, q) = (failover.clone(), queue.clone());
            let mut hb = every(failover.cfg.heartbeat_secs);
            tokio::spawn(async move {
                loop {
                    hb.tick().await;
                    let (f, q) = (f.clone(), q.clone());
                    let _ = tokio::task::spawn_blocking(move || f.heartbeat_round(&q)).await;
                }
            });
            let mut rep = every(failover.cfg.heartbeat_secs);
            tokio::spawn(async move {
                loop {
                    rep.tick().await;
                    let (f, q) = (failover.clone(), queue.clone());
                    let _ = tokio::task::spawn_blocking(move || f.replication_round(&q)).await;
                }
            });
        }
        PairRole::Standby => {
            let mut tick = every(1);
            tokio::spawn(async move {
                loop {
                    tick.tick().await;
                    let (f, q) = (failover.clone(), queue.clone());
                    if let Ok(Some(n)) =
                        tokio::task::spawn_blocking(move || f.standby_round(&q)).await
                    {
                        tracing::warn!("failover: took over {n} job(s) from the primary");
                    }
                }
            });
        }
    }
}

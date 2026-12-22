// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2026 ANOO Intelligence, LLC

//! One worker per printer. Jobs for a printer print strictly in order: if
//! the printer is unreachable, the head job is retried with exponential
//! backoff and later jobs wait behind it, so a label sequence never prints
//! out of order.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anoomark_zpl::status::{is_complete, parse_host_status, HostStatus};
use serde::Serialize;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use uuid::Uuid;

use crate::alerts::Alerter;
use crate::audit::{AuditError, AuditLog, Entry};
use crate::config::PrinterConfig;
use crate::job::{now_ms, Job, JobState};
use crate::spool::Spool;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const WRITE_TIMEOUT: Duration = Duration::from_secs(30);
/// How long a printer gets to answer `~HS`. Printers that never answer
/// (some emulators, non-Zebra devices) are printed to without a check.
const STATUS_TIMEOUT: Duration = Duration::from_secs(2);
/// Finished jobs kept in memory for status queries.
const KEEP_FINISHED: usize = 1000;

/// Health of a printer as seen by the agent.
#[derive(Debug, Clone, Default, Serialize)]
pub struct PrinterStatus {
    /// `unknown` until the first attempt, then `online`, `offline`
    /// (unreachable) or `error` (reachable, but reports a problem).
    pub state: &'static str,
    /// Problems the printer reports, e.g. "paper out", "head open".
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub problems: Vec<&'static str>,
    /// Jobs waiting or retrying.
    pub queued: usize,
    /// Last successful delivery (ms since epoch).
    pub last_success_ms: Option<u64>,
    /// Last delivery error.
    pub last_error: Option<String>,
}

/// Retry delay after `attempts` failures: 0.5 s, 1 s, 2 s … capped at 30 s.
pub fn backoff(attempts: u32) -> Duration {
    let ms = 500u64.saturating_mul(1u64 << attempts.saturating_sub(1).min(16));
    Duration::from_millis(ms.min(30_000))
}

/// When a job that keeps failing is given up.
#[derive(Debug, Clone, Copy)]
pub struct GiveUp {
    /// Failed attempts first (0 = never give up).
    pub attempts: u32,
    /// And at least this long since the job was accepted, so an outage of
    /// the printer or the network does not fail the jobs waiting for it.
    pub after: Duration,
}

impl GiveUp {
    fn now(&self, job: &Job, now_ms: u64) -> bool {
        self.attempts > 0
            && job.attempts >= self.attempts
            && u128::from(now_ms.saturating_sub(job.created_ms)) >= self.after.as_millis()
    }
}

/// Shown on a job, and recorded, when the agent stopped while sending it.
pub const MAY_HAVE_PRINTED: &str =
    "the agent stopped while sending this job; it may have printed already";

/// Shared queue state.
pub struct Queue {
    jobs: Mutex<HashMap<Uuid, Job>>,
    finished: Mutex<std::collections::VecDeque<Uuid>>,
    printers: HashMap<String, PrinterSlot>,
    spool: Spool,
    give_up: GiveUp,
    status_interval: Duration,
    audit: Arc<AuditLog>,
    alerter: Arc<Alerter>,
    /// Ids of finished jobs not yet reported to a failover standby, when
    /// failover is on.
    finished_log: Mutex<Option<Vec<Uuid>>>,
    /// Spooled jobs held back at start-up until [`Queue::resume_held`].
    held: Mutex<Option<Vec<Job>>>,
}

struct PrinterSlot {
    config: PrinterConfig,
    tx: mpsc::UnboundedSender<Uuid>,
    status: Mutex<PrinterStatus>,
    probe: Mutex<Probe>,
}

/// What the agent has learned about a printer's `~HS` support.
#[derive(Default)]
struct Probe {
    /// The printer has answered `~HS` at least once.
    answered: bool,
    /// Silent checks in a row from a printer that has never answered.
    silent: u32,
}

/// After this many silent checks from a printer that never answered
/// `~HS`, stop asking (it does not support status), so jobs do not wait
/// STATUS_TIMEOUT each.
const SILENT_BEFORE_GIVING_UP: u32 = 3;

/// Errors from [`Queue::submit`].
#[derive(Debug, thiserror::Error)]
pub enum SubmitError {
    /// No printer with that name.
    #[error("unknown printer `{0}`")]
    UnknownPrinter(String),
    /// Could not persist the job.
    #[error("could not write job to spool: {0}")]
    Spool(#[from] std::io::Error),
    /// Could not record the job in the audit log, so it was not accepted.
    #[error("could not write the audit log: {0}")]
    Audit(#[from] AuditError),
}

impl Queue {
    /// Create the queue, start one worker per printer, and resume any jobs
    /// left in the spool, unless `hold_resume` (a failover primary must
    /// first learn which jobs its standby printed; see
    /// [`Queue::resume_held`]).
    #[allow(clippy::too_many_arguments)]
    pub fn start(
        printers: &[PrinterConfig],
        spool: Spool,
        give_up: GiveUp,
        status_interval: Duration,
        audit: Arc<AuditLog>,
        alerter: Arc<Alerter>,
        hold_resume: bool,
    ) -> std::io::Result<Arc<Self>> {
        let mut slots = HashMap::new();
        let mut receivers = Vec::new();
        for p in printers {
            let (tx, rx) = mpsc::unbounded_channel();
            slots.insert(
                p.name.clone(),
                PrinterSlot {
                    config: p.clone(),
                    tx,
                    status: Mutex::new(PrinterStatus {
                        state: "unknown",
                        ..Default::default()
                    }),
                    probe: Mutex::new(Probe::default()),
                },
            );
            receivers.push((p.name.clone(), rx));
        }
        let (pending, unreadable) = spool.load()?;
        let q = Arc::new(Self {
            jobs: Mutex::new(HashMap::new()),
            finished: Mutex::new(Default::default()),
            printers: slots,
            spool,
            give_up,
            status_interval,
            audit,
            alerter,
            finished_log: Mutex::new(None),
            held: Mutex::new(Some(Vec::new())),
        });
        for (name, rx) in receivers {
            tokio::spawn(worker(q.clone(), name, rx));
        }
        for name in unreadable {
            let entry = Entry {
                event: "spool_unreadable".into(),
                actor: None,
                job: None,
                printer: None,
                template: None,
                version: None,
                content_sha256: None,
                copies: None,
                detail: Some(format!("{name} is not a job; moved to unreadable/")),
            };
            if let Err(e) = q.audit.append(entry, now_ms()) {
                q.alerter.audit_broken(&e.to_string());
            }
        }
        for job in pending {
            if !q.printers.contains_key(&job.printer) {
                tracing::error!(job = %job.id, printer = %job.printer, "spooled job for unknown printer; leaving it in the spool");
                let _ = q.record(
                    "job_not_resumed",
                    &job,
                    Some(format!(
                        "no printer named `{}` in the configuration; left in the spool",
                        job.printer
                    )),
                );
                continue;
            }
            if let Some(h) = q.held.lock().unwrap().as_mut() {
                h.push(job);
            }
        }
        if !hold_resume {
            q.resume_held(&std::collections::HashSet::new());
        }
        Ok(q)
    }

    /// Whether spooled jobs are still held back at start-up.
    pub fn holding(&self) -> bool {
        self.held.lock().unwrap().is_some()
    }

    /// Resume the jobs held at start-up, except those in `handed_over`
    /// (printed by a failover standby), which are dropped. Only the first
    /// call does anything.
    pub fn resume_held(&self, handed_over: &std::collections::HashSet<Uuid>) {
        let Some(held) = self.held.lock().unwrap().take() else {
            return;
        };
        for mut job in held {
            if handed_over.contains(&job.id) {
                if let Err(e) = self.record("job_handed_over", &job, None) {
                    tracing::error!(job = %job.id, "could not audit a handed-over job: {e}");
                }
                if let Err(e) = self.spool.remove(&job) {
                    tracing::error!(job = %job.id, "could not remove a handed-over job from the spool: {e}");
                }
                continue;
            }
            // Jobs spooled by a version without the audit log, or left by
            // a crash, print only with a record that says so. A job that
            // was being sent may have printed: it prints again (a missing
            // label stops a shipment), and the record and the job say so.
            let note = (job.state == JobState::Printing).then(|| MAY_HAVE_PRINTED.to_string());
            if note.is_some() {
                job.last_error = note.clone();
            }
            if let Err(e) = self.record("job_resumed", &job, note) {
                tracing::error!(job = %job.id, "not resuming spooled job, the audit log refused it: {e}");
                continue;
            }
            tracing::info!(job = %job.id, printer = %job.printer, "resuming spooled job");
            job.state = JobState::Queued;
            self.enqueue(job);
        }
    }

    /// Printer configuration by name.
    pub fn printer(&self, name: &str) -> Option<&PrinterConfig> {
        self.printers.get(name).map(|s| &s.config)
    }

    /// Persist and enqueue a job; returns once it is durable.
    pub fn submit(&self, job: Job) -> Result<Uuid, SubmitError> {
        if !self.printers.contains_key(&job.printer) {
            return Err(SubmitError::UnknownPrinter(job.printer));
        }
        // No audit record, no job: a label must never print untraced, so
        // the record comes first. If the spool write then fails, a second
        // record says the job was dropped.
        self.record("job_accepted", &job, None)?;
        if let Err(e) = self.spool.save(&job) {
            let _ = self.record(
                "job_dropped",
                &job,
                Some(format!("spool write failed: {e}")),
            );
            return Err(e.into());
        }
        let id = job.id;
        self.enqueue(job);
        Ok(id)
    }

    /// The audit log.
    pub fn audit(&self) -> &AuditLog {
        &self.audit
    }

    /// Append an audit record about `job`.
    fn record(&self, event: &str, job: &Job, detail: Option<String>) -> Result<(), AuditError> {
        let entry = Entry {
            event: event.into(),
            actor: job.actor.clone(),
            job: Some(job.id),
            printer: Some(job.printer.clone()),
            template: job.template.clone(),
            version: job.template_version,
            content_sha256: job.content_sha256.clone(),
            // 0: a job spooled before copies were recorded.
            copies: Some(job.copies).filter(|c| *c > 0),
            detail,
        };
        let res = self.audit.append(entry, now_ms()).map(|_| ());
        if let Err(e) = &res {
            self.alerter.audit_broken(&e.to_string());
        }
        res
    }

    /// Append an audit record about `job` with a given event name.
    pub fn record_event(
        &self,
        event: &str,
        job: &Job,
        detail: Option<String>,
    ) -> Result<(), AuditError> {
        self.record(event, job, detail)
    }

    /// Tell the alerter a printer's current state.
    fn report(&self, slot: &PrinterSlot) {
        let (state, problems) = {
            let st = slot.status.lock().unwrap();
            (
                st.state,
                st.problems
                    .iter()
                    .map(|p| p.to_string())
                    .collect::<Vec<_>>(),
            )
        };
        self.alerter
            .printer_state(&slot.config.name, state, &problems);
    }

    fn enqueue(&self, job: Job) {
        let (id, printer) = (job.id, job.printer.clone());
        self.jobs.lock().unwrap().insert(id, job);
        let slot = &self.printers[&printer];
        slot.status.lock().unwrap().queued += 1;
        let _ = slot.tx.send(id);
    }

    /// Snapshot of a job.
    pub fn job(&self, id: Uuid) -> Option<Job> {
        self.jobs.lock().unwrap().get(&id).cloned()
    }

    /// Snapshot of all printers and their status, sorted by name.
    pub fn printers(&self) -> Vec<(PrinterConfig, PrinterStatus)> {
        let mut v: Vec<_> = self
            .printers
            .values()
            .map(|s| (s.config.clone(), s.status.lock().unwrap().clone()))
            .collect();
        v.sort_by(|a, b| a.0.name.cmp(&b.0.name));
        v
    }

    fn update(&self, id: Uuid, f: impl FnOnce(&mut Job)) -> Option<Job> {
        let mut jobs = self.jobs.lock().unwrap();
        let job = jobs.get_mut(&id)?;
        f(job);
        Some(job.clone())
    }

    /// Start keeping the ids of finished jobs for [`Queue::take_finished`].
    pub fn track_finished(&self) {
        let mut log = self.finished_log.lock().unwrap();
        if log.is_none() {
            *log = Some(Vec::new());
        }
    }

    /// Ids of jobs printed or given up since the last call.
    pub fn take_finished(&self) -> Vec<Uuid> {
        self.finished_log
            .lock()
            .unwrap()
            .as_mut()
            .map(std::mem::take)
            .unwrap_or_default()
    }

    /// Put ids back that could not be reported.
    pub fn untake_finished(&self, ids: Vec<Uuid>) {
        if let Some(log) = self.finished_log.lock().unwrap().as_mut() {
            log.extend(ids);
        }
    }

    /// Jobs not yet printed or given up.
    pub fn pending(&self) -> Vec<Job> {
        let mut v: Vec<Job> = self
            .jobs
            .lock()
            .unwrap()
            .values()
            .filter(|j| !matches!(j.state, JobState::Done | JobState::Failed))
            .cloned()
            .collect();
        v.sort_by_key(|j| (j.created_ms, j.id));
        v
    }

    /// Take over a job another agent accepted (failover): audit it, spool
    /// it and queue it like a new job.
    pub fn adopt(&self, mut job: Job) -> Result<Uuid, SubmitError> {
        if !self.printers.contains_key(&job.printer) {
            return Err(SubmitError::UnknownPrinter(job.printer));
        }
        job.state = JobState::Queued;
        job.attempts = 0;
        self.record("job_taken_over", &job, None)?;
        self.spool.save(&job)?;
        let id = job.id;
        self.enqueue(job);
        Ok(id)
    }

    /// Drop a job that another agent has taken over and printed, unless it
    /// is being sent right now. Returns whether it was dropped.
    pub fn hand_over(&self, id: Uuid) -> bool {
        let job = {
            let mut jobs = self.jobs.lock().unwrap();
            match jobs.get(&id) {
                Some(j) if matches!(j.state, JobState::Queued | JobState::Retrying) => {
                    jobs.remove(&id)
                }
                _ => None,
            }
        };
        let Some(job) = job else {
            return false;
        };
        if let Err(e) = self.record("job_handed_over", &job, None) {
            tracing::error!(job = %id, "could not audit a handed-over job: {e}");
        }
        if let Err(e) = self.spool.remove(&job) {
            tracing::error!(job = %id, "could not remove a handed-over job from the spool: {e}");
        }
        if let Some(slot) = self.printers.get(&job.printer) {
            let mut st = slot.status.lock().unwrap();
            st.queued = st.queued.saturating_sub(1);
        }
        true
    }

    fn finish(&self, id: Uuid) {
        if let Some(log) = self.finished_log.lock().unwrap().as_mut() {
            log.push(id);
        }
        let mut fin = self.finished.lock().unwrap();
        fin.push_back(id);
        while fin.len() > KEEP_FINISHED {
            if let Some(old) = fin.pop_front() {
                self.jobs.lock().unwrap().remove(&old);
            }
        }
    }
}

/// Prefix of a printer address that names a local device or file instead
/// of a network port: `device:/dev/usb/lp0` (a USB printer on Linux) or
/// `device:\\localhost\Zebra` (a shared printer queue on Windows).
pub const DEVICE_PREFIX: &str = "device:";

async fn send(address: &str, payload: &[u8]) -> std::io::Result<()> {
    if let Some(path) = address.strip_prefix(DEVICE_PREFIX) {
        let path = std::path::PathBuf::from(path);
        let data = payload.to_vec();
        let write = tokio::task::spawn_blocking(move || write_device(&path, &data));
        return tokio::time::timeout(WRITE_TIMEOUT, write)
            .await
            .map_err(|_| std::io::Error::new(std::io::ErrorKind::TimedOut, "write timed out"))?
            .map_err(std::io::Error::other)?;
    }
    let mut s = tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect(address))
        .await
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::TimedOut, "connect timed out"))??;
    tokio::time::timeout(WRITE_TIMEOUT, async {
        s.write_all(payload).await?;
        s.flush().await?;
        s.shutdown().await
    })
    .await
    .map_err(|_| std::io::Error::new(std::io::ErrorKind::TimedOut, "write timed out"))?
}

/// Write raw printer language to a device node or printer share. The file is
/// never truncated. On Linux it is never created either, so an unplugged USB
/// printer shows up as an error (and the job is retried) instead of filling a
/// regular file; Windows needs `create` to open a printer share.
pub fn write_device(path: &std::path::Path, payload: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create(cfg!(windows))
        .truncate(false)
        .open(path)?;
    f.write_all(payload)?;
    f.flush()
}

/// A printer's answer to `~HS`.
#[derive(Debug)]
pub enum StatusReply {
    /// A complete, parsed host status.
    Status(HostStatus),
    /// Connected, but no reply in time. Zebra printers send nothing while
    /// in media out, ribbon out, head open, rewinder full or head
    /// over-temperature; other devices never answer.
    Silent,
    /// Some bytes, but not a host status (logged, never fatal).
    Garbled(String),
}

/// Ask a network printer for its host status. Errors are connection
/// failures only.
pub async fn query_status(address: &str) -> std::io::Result<StatusReply> {
    let mut s = tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect(address))
        .await
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::TimedOut, "connect timed out"))??;
    s.write_all(b"~HS").await?;
    s.flush().await?;
    let mut buf = Vec::with_capacity(128);
    let read = tokio::time::timeout(STATUS_TIMEOUT, async {
        let mut chunk = [0u8; 256];
        while !is_complete(&buf) && buf.len() < 4096 {
            let n = s.read(&mut chunk).await?;
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&chunk[..n]);
        }
        Ok::<_, std::io::Error>(())
    })
    .await;
    let _ = s.shutdown().await;
    if let Ok(Err(e)) = read {
        if buf.is_empty() {
            return Err(e);
        }
    }
    if buf.is_empty() {
        return Ok(StatusReply::Silent);
    }
    Ok(match parse_host_status(&buf) {
        Ok(st) => StatusReply::Status(st),
        Err(e) => StatusReply::Garbled(e.to_string()),
    })
}

/// Outcome of a pre-print status check.
enum Check {
    /// Print now (ready, or the printer does not report status).
    Go,
    /// Reachable but not ready; hold the job in the spool.
    Hold(Vec<&'static str>),
    /// Unreachable.
    Down(String),
}

async fn check(slot: &PrinterSlot) -> Check {
    let address = &slot.config.address;
    if !slot.config.status_check || address.starts_with(DEVICE_PREFIX) {
        return Check::Go;
    }
    {
        let p = slot.probe.lock().unwrap();
        if !p.answered && p.silent >= SILENT_BEFORE_GIVING_UP {
            return Check::Go;
        }
    }
    let result = query_status(address).await;
    let mut probe = slot.probe.lock().unwrap();
    let mut st = slot.status.lock().unwrap();
    match result {
        Ok(StatusReply::Status(hs)) => {
            probe.answered = true;
            probe.silent = 0;
            if hs.is_ready() {
                st.state = "online";
                st.problems.clear();
                Check::Go
            } else {
                let problems = hs.problems();
                st.state = "error";
                st.problems = problems.clone();
                st.last_error = Some(format!("printer reports: {}", problems.join(", ")));
                Check::Hold(problems)
            }
        }
        // A printer that has answered before and now stays silent is most
        // likely out of paper or open: hold, do not print into it.
        Ok(StatusReply::Silent) if probe.answered => {
            let problems = vec!["no status reply (paper out, head open or ribbon out?)"];
            st.state = "error";
            st.problems = problems.clone();
            st.last_error = Some(problems[0].to_string());
            Check::Hold(problems)
        }
        Ok(StatusReply::Silent) => {
            probe.silent += 1;
            if probe.silent == SILENT_BEFORE_GIVING_UP {
                tracing::info!(printer = %slot.config.name, "printer does not answer ~HS; printing without status checks");
            }
            Check::Go
        }
        Ok(StatusReply::Garbled(e)) => {
            tracing::warn!(printer = %slot.config.name, "unexpected ~HS reply, printing anyway: {e}");
            Check::Go
        }
        Err(e) => {
            let msg = format!("{address}: {e}");
            st.state = "offline";
            st.problems.clear();
            st.last_error = Some(msg.clone());
            Check::Down(msg)
        }
    }
}

async fn worker(q: Arc<Queue>, name: String, mut rx: mpsc::UnboundedReceiver<Uuid>) {
    let slot = &q.printers[&name];
    let address = slot.config.address.clone();
    let poll = slot.config.status_check
        && !address.starts_with(DEVICE_PREFIX)
        && !q.status_interval.is_zero();
    let mut idle = tokio::time::interval(if poll {
        q.status_interval
    } else {
        Duration::from_secs(3600)
    });
    idle.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        let id = tokio::select! {
            id = rx.recv() => match id { Some(id) => id, None => break },
            _ = idle.tick() => {
                if poll {
                    let _ = check(slot).await;
                    q.report(slot);
                }
                continue;
            }
        };
        let mut holds = 0u32;
        while let Some(job) = q.update(id, |j| {
            j.state = JobState::Printing;
            j.attempts += 1;
        }) {
            let checked = check(slot).await;
            q.report(slot);
            let sent = match checked {
                Check::Go => {
                    // On disk as "printing" while it is sent, so a restart
                    // knows it may have printed.
                    if let Err(e) = q.spool.save(&job) {
                        tracing::error!(job = %id, "could not mark the job as printing in the spool: {e}");
                    }
                    send(&address, job.payload.as_bytes())
                        .await
                        .map_err(|e| format!("{address}: {e}"))
                }
                Check::Down(msg) => Err(msg),
                Check::Hold(problems) => {
                    // Not the printer's fault in a way retrying fixes on its
                    // own, so it does not count toward max_attempts.
                    holds += 1;
                    let msg = format!("printer reports: {}", problems.join(", "));
                    let job = q.update(id, |j| {
                        j.attempts -= 1;
                        j.state = JobState::Retrying;
                        j.last_error = Some(msg.clone());
                    });
                    if let Some(job) = &job {
                        let _ = q.spool.save(job);
                    }
                    let wait = backoff(holds)
                        .max(Duration::from_secs(2))
                        .min(Duration::from_secs(15));
                    tracing::warn!(job = %id, printer = %name, "holding job, {msg}; checking again in {wait:?}");
                    tokio::time::sleep(wait).await;
                    continue;
                }
            };
            match sent {
                Ok(()) => {
                    let job = q.update(id, |j| {
                        j.state = JobState::Done;
                        j.last_error = None;
                    });
                    if let Some(job) = job {
                        if let Err(e) = q.record("job_printed", &job, None) {
                            tracing::error!(job = %id, "could not write audit record for printed job: {e}");
                        }
                        if let Err(e) = q.spool.remove(&job) {
                            tracing::error!(job = %id, "could not remove printed job from spool: {e}");
                        }
                    }
                    let mut st = slot.status.lock().unwrap();
                    st.state = "online";
                    st.problems.clear();
                    st.last_error = None;
                    st.queued = st.queued.saturating_sub(1);
                    st.last_success_ms = Some(now_ms());
                    drop(st);
                    q.report(slot);
                    tracing::info!(job = %id, printer = %name, "printed");
                    q.finish(id);
                    break;
                }
                Err(msg) => {
                    {
                        let mut st = slot.status.lock().unwrap();
                        st.state = "offline";
                        st.last_error = Some(msg.clone());
                    }
                    q.report(slot);
                    let give_up = q.give_up.now(&job, now_ms());
                    let job = q.update(id, |j| {
                        j.state = if give_up {
                            JobState::Failed
                        } else {
                            JobState::Retrying
                        };
                        j.last_error = Some(msg.clone());
                    });
                    if give_up {
                        tracing::error!(job = %id, printer = %name, attempts = job.as_ref().map(|j| j.attempts), "giving up: {msg}");
                        if let Some(job) = &job {
                            if let Err(e) = q.record("job_failed", job, Some(msg.clone())) {
                                tracing::error!(job = %id, "could not write audit record for failed job: {e}");
                            }
                            let _ = q.spool.fail(job);
                        }
                        q.alerter.job_failed(&name, &id.to_string(), &msg);
                        let mut st = slot.status.lock().unwrap();
                        st.queued = st.queued.saturating_sub(1);
                        drop(st);
                        q.finish(id);
                        break;
                    }
                    if let Some(job) = &job {
                        let _ = q.spool.save(job);
                    }
                    let wait = backoff(job.map_or(1, |j| j.attempts));
                    tracing::warn!(job = %id, printer = %name, "print failed, retrying in {wait:?}: {msg}");
                    tokio::time::sleep(wait).await;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_outage_shorter_than_the_wait_fails_nothing() {
        let rule = GiveUp {
            attempts: 20,
            after: Duration::from_secs(3600),
        };
        let mut job: Job = serde_json::from_str(
            r#"{"id":"6f2c1a3e-9a4b-4b39-9d55-2f1d1b8c7e10","printer":"P","payload":"","source":"api","created_ms":0,"state":"retrying","attempts":500}"#,
        )
        .unwrap();
        assert!(
            !rule.now(&job, 3_599_999),
            "many attempts, but not long enough"
        );
        assert!(rule.now(&job, 3_600_000));
        job.attempts = 19;
        assert!(
            !rule.now(&job, 10_000_000),
            "long enough, but too few attempts"
        );
        assert!(!GiveUp {
            attempts: 0,
            ..rule
        }
        .now(&job, u64::MAX));
    }

    #[test]
    fn backoff_grows_and_caps() {
        assert_eq!(backoff(1), Duration::from_millis(500));
        assert_eq!(backoff(2), Duration::from_secs(1));
        assert_eq!(backoff(4), Duration::from_secs(4));
        assert_eq!(backoff(50), Duration::from_secs(30));
    }
}

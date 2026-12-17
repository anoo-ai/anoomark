// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2026 ANOO Intelligence, LLC

//! Webhook alerts: a printer in error or offline, a job that failed for
//! good, an audit log that stopped accepting records. See `docs/alerts.md`.
//!
//! First draft by Gemini 4 Neon (agy); reviewed by the maintainer (see
//! `docs/ai-provenance.md`).

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;
use tokio::time::{Instant, MissedTickBehavior};

/// At most one `job_failed` alert per printer in this window.
const JOB_FAILED_WINDOW: Duration = Duration::from_secs(60);

/// At most this many webhook calls at once.
static DELIVERIES: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);

const AUDIT_BROKEN_COOLDOWN: Duration = Duration::from_secs(10 * 60);

/// Categories of alert events emitted by the printing agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    /// A printer reported an error condition (e.g., paper out or head open).
    PrinterError,
    /// A printer became unreachable.
    PrinterOffline,
    /// A previously errored or offline printer returned to online status.
    PrinterRecovered,
    /// A print job permanently failed.
    JobFailed,
    /// The audit log stopped accepting records.
    AuditBroken,
}

impl EventKind {
    /// Returns a list containing every [`EventKind`] variant.
    #[must_use]
    pub fn all() -> Vec<EventKind> {
        vec![
            Self::PrinterError,
            Self::PrinterOffline,
            Self::PrinterRecovered,
            Self::JobFailed,
            Self::AuditBroken,
        ]
    }
}

/// Payload format used when delivering alerts to a webhook.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Format {
    /// Posts the [`Alert`] serialized directly as JSON.
    #[default]
    Json,
    /// Posts `{"text": "AnooMark <site>: <message>"}`, accepted by Slack and Teams webhooks.
    Text,
}

/// Configuration for a single alert webhook destination.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AlertConfig {
    /// Destination webhook URL.
    pub url: String,
    /// Event kinds that should be delivered to this webhook.
    #[serde(default = "EventKind::all")]
    pub events: Vec<EventKind>,
    /// Payload format for outgoing webhook requests.
    #[serde(default)]
    pub format: Format,
    /// Optional environment variable name whose value is sent as the `Authorization` header.
    #[serde(default)]
    pub auth_header_env: Option<String>,
}

/// An alert payload produced by the printing agent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Alert {
    /// Category of the alert event.
    pub event: EventKind,
    /// Site identifier where the agent is running.
    pub site: String,
    /// Printer name associated with the alert, if applicable.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub printer: Option<String>,
    /// Human-readable description of the alert.
    pub message: String,
    /// Timestamp of the alert in milliseconds since the Unix epoch.
    pub time_ms: u64,
}

/// Abstraction for delivering formatted alert payloads to a webhook URL.
pub trait Sender: Send + Sync + 'static {
    /// Sends `body` to `url`, optionally including an `Authorization` header value.
    ///
    /// # Errors
    ///
    /// Returns an error description if the transport fails or the endpoint responds with a
    /// non-2xx status code.
    fn send(&self, url: &str, body: &str, auth: Option<&str>) -> Result<(), String>;
}

/// Blocking HTTP webhook sender backed by `ureq`.
#[derive(Debug, Default, Clone, Copy)]
pub struct HttpSender;

impl Sender for HttpSender {
    fn send(&self, url: &str, body: &str, auth: Option<&str>) -> Result<(), String> {
        let mut req = ureq::post(url).header("Content-Type", "application/json");
        if let Some(auth_value) = auth {
            req = req.header("Authorization", auth_value);
        }
        let resp = req
            .config()
            .timeout_global(Some(Duration::from_secs(10)))
            .http_status_as_error(false)
            .build()
            .send(body)
            .map_err(|err| err.to_string())?;
        let status = resp.status();
        if status.is_success() {
            Ok(())
        } else {
            Err(format!("webhook returned HTTP {status}"))
        }
    }
}

#[derive(Debug, Clone)]
struct Candidate {
    state: String,
    problems: Vec<String>,
    since_ms: u64,
}

#[derive(Debug, Clone)]
struct PrinterEntry {
    reported_state: String,
    reported_problems: Vec<String>,
    candidate: Candidate,
}

/// Pure state-transition debouncer that suppresses transient printer state blips.
#[derive(Debug, Clone)]
pub struct Debouncer {
    grace_ms: u64,
    printers: BTreeMap<String, PrinterEntry>,
}

impl Debouncer {
    /// Creates a new [`Debouncer`] requiring states to remain stable for `grace_ms` milliseconds.
    #[must_use]
    pub fn new(grace_ms: u64) -> Self {
        Self {
            grace_ms,
            printers: BTreeMap::new(),
        }
    }

    /// Records the latest observed state and problems for `printer` at timestamp `now_ms`.
    pub fn observe(&mut self, printer: &str, state: &str, problems: &[String], now_ms: u64) {
        if let Some(entry) = self.printers.get_mut(printer) {
            if entry.candidate.state != state || entry.candidate.problems != problems {
                entry.candidate = Candidate {
                    state: state.to_string(),
                    problems: problems.to_vec(),
                    since_ms: now_ms,
                };
            }
        } else {
            self.printers.insert(
                printer.to_string(),
                PrinterEntry {
                    reported_state: "unknown".to_string(),
                    reported_problems: Vec::new(),
                    candidate: Candidate {
                        state: state.to_string(),
                        problems: problems.to_vec(),
                        since_ms: now_ms,
                    },
                },
            );
        }
    }

    /// Emits alerts for any printers whose candidate state has been stable for at least
    /// `grace_ms` and differs from the last reported state or problem list.
    ///
    /// Output alerts are sorted by printer name.
    pub fn due(&mut self, site: &str, now_ms: u64) -> Vec<Alert> {
        let mut alerts = Vec::new();

        for (printer, entry) in &mut self.printers {
            let changed = entry.candidate.state != entry.reported_state
                || entry.candidate.problems != entry.reported_problems;
            let stable = now_ms.saturating_sub(entry.candidate.since_ms) >= self.grace_ms;

            if !changed || !stable {
                continue;
            }

            let prev_state =
                std::mem::replace(&mut entry.reported_state, entry.candidate.state.clone());
            entry
                .reported_problems
                .clone_from(&entry.candidate.problems);

            match entry.reported_state.as_str() {
                "error" => {
                    let joined = entry.reported_problems.join(", ");
                    alerts.push(Alert {
                        event: EventKind::PrinterError,
                        site: site.to_string(),
                        printer: Some(printer.clone()),
                        message: format!("printer {printer}: {joined}"),
                        time_ms: now_ms,
                    });
                }
                "offline" => {
                    alerts.push(Alert {
                        event: EventKind::PrinterOffline,
                        site: site.to_string(),
                        printer: Some(printer.clone()),
                        message: format!("printer {printer} is not reachable"),
                        time_ms: now_ms,
                    });
                }
                "online" if prev_state == "error" || prev_state == "offline" => {
                    alerts.push(Alert {
                        event: EventKind::PrinterRecovered,
                        site: site.to_string(),
                        printer: Some(printer.clone()),
                        message: format!("printer {printer} is back online"),
                        time_ms: now_ms,
                    });
                }
                _ => {}
            }
        }

        alerts
    }
}

enum AlerterMessage {
    PrinterState {
        printer: String,
        state: String,
        problems: Vec<String>,
    },
    JobFailed {
        printer: String,
        job: String,
        error: String,
    },
    AuditBroken {
        error: String,
    },
}

/// Asynchronous alert dispatcher that debounces printer state changes and delivers webhooks.
pub struct Alerter {
    tx: Option<mpsc::UnboundedSender<AlerterMessage>>,
    retry_delays: Vec<Duration>,
}

impl Alerter {
    /// Starts an [`Alerter`] with default retry delays (2 s and 10 s).
    ///
    /// If `configs` is empty, no background task is spawned and all methods are no-ops.
    #[must_use]
    pub fn start(
        configs: Vec<AlertConfig>,
        site: String,
        sender: Arc<dyn Sender>,
        grace: Duration,
    ) -> Arc<Alerter> {
        Self::start_with_retry_delays(
            configs,
            site,
            sender,
            grace,
            vec![Duration::from_secs(2), Duration::from_secs(10)],
        )
    }

    #[must_use]
    pub(crate) fn start_with_retry_delays(
        configs: Vec<AlertConfig>,
        site: String,
        sender: Arc<dyn Sender>,
        grace: Duration,
        retry_delays: Vec<Duration>,
    ) -> Arc<Alerter> {
        if configs.is_empty() {
            return Arc::new(Self {
                tx: None,
                retry_delays,
            });
        }

        let (tx, mut rx) = mpsc::unbounded_channel();
        let alerter = Arc::new(Self {
            tx: Some(tx),
            retry_delays,
        });
        let delays = alerter.retry_delays.clone();
        let grace_ms = u64::try_from(grace.as_millis()).unwrap_or(u64::MAX);

        tokio::spawn(async move {
            let mut debouncer = Debouncer::new(grace_ms);
            let mut ticker = tokio::time::interval(Duration::from_secs(1));
            ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);
            let mut last_audit_broken: Option<Instant> = None;
            // One job_failed alert per printer per minute: a dead printer
            // with a long queue must not flood the webhook.
            let mut last_job_failed: std::collections::HashMap<String, Instant> =
                Default::default();

            loop {
                tokio::select! {
                    _ = ticker.tick() => {
                        let alerts = debouncer.due(&site, now_ms());
                        for alert in alerts {
                            deliver_alert(&configs, &sender, &delays, &alert);
                        }
                    }
                    msg = rx.recv() => {
                        match msg {
                            Some(AlerterMessage::PrinterState { printer, state, problems }) => {
                                debouncer.observe(&printer, &state, &problems, now_ms());
                            }
                            Some(AlerterMessage::JobFailed { printer, job, error }) => {
                                let recent = last_job_failed
                                    .get(&printer)
                                    .is_some_and(|t| t.elapsed() < JOB_FAILED_WINDOW);
                                if recent {
                                    continue;
                                }
                                last_job_failed.insert(printer.clone(), Instant::now());
                                let alert = Alert {
                                    event: EventKind::JobFailed,
                                    site: site.clone(),
                                    printer: Some(printer.clone()),
                                    message: format!("job {job} on printer {printer} failed: {error}"),
                                    time_ms: now_ms(),
                                };
                                deliver_alert(&configs, &sender, &delays, &alert);
                            }
                            Some(AlerterMessage::AuditBroken { error }) => {
                                let should_send = last_audit_broken
                                    .is_none_or(|last| last.elapsed() >= AUDIT_BROKEN_COOLDOWN);
                                if should_send {
                                    last_audit_broken = Some(Instant::now());
                                    let alert = Alert {
                                        event: EventKind::AuditBroken,
                                        site: site.clone(),
                                        printer: None,
                                        message: format!("audit log stopped accepting records: {error}"),
                                        time_ms: now_ms(),
                                    };
                                    deliver_alert(&configs, &sender, &delays, &alert);
                                }
                            }
                            None => break,
                        }
                    }
                }
            }
        });

        alerter
    }

    /// Reports the latest observed state and problems for a printer.
    pub fn printer_state(&self, printer: &str, state: &str, problems: &[String]) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(AlerterMessage::PrinterState {
                printer: printer.to_string(),
                state: state.to_string(),
                problems: problems.to_vec(),
            });
        }
    }

    /// Enqueues an immediate [`EventKind::JobFailed`] alert.
    pub fn job_failed(&self, printer: &str, job: &str, error: &str) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(AlerterMessage::JobFailed {
                printer: printer.to_string(),
                job: job.to_string(),
                error: error.to_string(),
            });
        }
    }

    /// Enqueues an immediate [`EventKind::AuditBroken`] alert, rate-limited to at most once
    /// every 10 minutes.
    pub fn audit_broken(&self, error: &str) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(AlerterMessage::AuditBroken {
                error: error.to_string(),
            });
        }
    }
}

fn format_body(alert: &Alert, format: Format) -> String {
    match format {
        Format::Json => {
            serde_json::to_string(alert).expect("Alert serialization to JSON is infallible")
        }
        Format::Text => {
            let line = format!("AnooMark {}: {}", alert.site, alert.message);
            serde_json::json!({ "text": line }).to_string()
        }
    }
}

fn deliver_alert(
    configs: &[AlertConfig],
    sender: &Arc<dyn Sender>,
    retry_delays: &[Duration],
    alert: &Alert,
) {
    for config in configs {
        if !config.events.contains(&alert.event) {
            continue;
        }

        let url = config.url.clone();
        let body = format_body(alert, config.format);
        let auth = config
            .auth_header_env
            .as_deref()
            .and_then(|var| std::env::var(var).ok());
        let sender = Arc::clone(sender);
        let delays = retry_delays.to_vec();
        let event = alert.event;

        tokio::spawn(async move {
            let Ok(_permit) = DELIVERIES.acquire().await else {
                return;
            };
            let total_attempts = delays.len() + 1;
            for attempt in 0..total_attempts {
                let sender = Arc::clone(&sender);
                let url_clone = url.clone();
                let body_clone = body.clone();
                let auth_clone = auth.clone();
                let result = tokio::task::spawn_blocking(move || {
                    sender.send(&url_clone, &body_clone, auth_clone.as_deref())
                })
                .await;

                let err_msg = match result {
                    Ok(Ok(())) => return,
                    Ok(Err(err)) => err,
                    Err(join_err) => format!("sender task panicked: {join_err}"),
                };

                if let Some(&delay) = delays.get(attempt) {
                    tokio::time::sleep(delay).await;
                } else {
                    tracing::warn!(
                        event = ?event,
                        attempts = total_attempts,
                        error = %err_msg,
                        "failed to deliver alert after retries"
                    );
                }
            }
        });
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Mutex;

    use super::*;

    #[test]
    fn debouncer_short_blip_produces_nothing() {
        let mut debouncer = Debouncer::new(5_000);
        debouncer.observe("p1", "online", &[], 0);
        assert!(debouncer.due("plant-a", 5_000).is_empty());

        debouncer.observe("p1", "error", &["paper out".to_string()], 10_000);
        assert!(debouncer.due("plant-a", 14_000).is_empty());

        debouncer.observe("p1", "online", &[], 14_500);
        assert!(debouncer.due("plant-a", 25_000).is_empty());
    }

    #[test]
    fn debouncer_error_then_recovery_emits_once_each() {
        let mut debouncer = Debouncer::new(5_000);
        debouncer.observe("p1", "error", &["paper out".to_string()], 1_000);
        assert!(debouncer.due("plant-a", 5_999).is_empty());

        let alerts = debouncer.due("plant-a", 6_000);
        assert_eq!(alerts.len(), 1);
        assert_eq!(alerts[0].event, EventKind::PrinterError);
        assert_eq!(alerts[0].site, "plant-a");
        assert_eq!(alerts[0].printer.as_deref(), Some("p1"));
        assert_eq!(alerts[0].message, "printer p1: paper out");
        assert_eq!(alerts[0].time_ms, 6_000);

        assert!(debouncer.due("plant-a", 12_000).is_empty());

        debouncer.observe("p1", "online", &[], 15_000);
        assert!(debouncer.due("plant-a", 19_999).is_empty());

        let alerts = debouncer.due("plant-a", 20_000);
        assert_eq!(alerts.len(), 1);
        assert_eq!(alerts[0].event, EventKind::PrinterRecovered);
        assert_eq!(alerts[0].printer.as_deref(), Some("p1"));
        assert_eq!(alerts[0].message, "printer p1 is back online");
        assert_eq!(alerts[0].time_ms, 20_000);
    }

    #[test]
    fn debouncer_unknown_to_online_produces_nothing() {
        let mut debouncer = Debouncer::new(1_000);
        debouncer.observe("p1", "online", &[], 0);
        assert!(debouncer.due("plant-a", 2_000).is_empty());
    }

    #[test]
    fn debouncer_problem_change_while_in_error_emits_new_alert() {
        let mut debouncer = Debouncer::new(3_000);
        debouncer.observe("p1", "error", &["paper out".to_string()], 0);
        let first = debouncer.due("plant-a", 3_000);
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].message, "printer p1: paper out");

        debouncer.observe(
            "p1",
            "error",
            &["paper out".to_string(), "ribbon out".to_string()],
            4_000,
        );
        assert!(debouncer.due("plant-a", 6_999).is_empty());

        let second = debouncer.due("plant-a", 7_000);
        assert_eq!(second.len(), 1);
        assert_eq!(second[0].event, EventKind::PrinterError);
        assert_eq!(second[0].message, "printer p1: paper out, ribbon out");
    }

    #[test]
    fn debouncer_two_printers_sorted_by_name() {
        let mut debouncer = Debouncer::new(1_000);
        debouncer.observe("zebra-2", "offline", &[], 0);
        debouncer.observe("alpha-1", "error", &["head open".to_string()], 0);

        let alerts = debouncer.due("plant-a", 1_000);
        assert_eq!(alerts.len(), 2);
        assert_eq!(alerts[0].printer.as_deref(), Some("alpha-1"));
        assert_eq!(alerts[0].event, EventKind::PrinterError);
        assert_eq!(alerts[1].printer.as_deref(), Some("zebra-2"));
        assert_eq!(alerts[1].event, EventKind::PrinterOffline);
        assert_eq!(alerts[1].message, "printer zebra-2 is not reachable");
    }

    #[test]
    fn body_formats_json_and_text() {
        let alert = Alert {
            event: EventKind::PrinterError,
            site: "line-4".to_string(),
            printer: Some("zebra-1".to_string()),
            message: "printer zebra-1: paper out".to_string(),
            time_ms: 1_700_000_000_000,
        };

        let json_body = format_body(&alert, Format::Json);
        let parsed_json: serde_json::Value =
            serde_json::from_str(&json_body).expect("json body should be valid JSON");
        assert_eq!(
            parsed_json,
            serde_json::json!({
                "event": "printer_error",
                "site": "line-4",
                "printer": "zebra-1",
                "message": "printer zebra-1: paper out",
                "time_ms": 1_700_000_000_000_u64,
            })
        );

        let text_body = format_body(&alert, Format::Text);
        let parsed_text: serde_json::Value =
            serde_json::from_str(&text_body).expect("text body should be valid JSON");
        assert_eq!(
            parsed_text,
            serde_json::json!({
                "text": "AnooMark line-4: printer zebra-1: paper out",
            })
        );
    }

    struct RecordingSender {
        calls: Mutex<Vec<(String, String)>>,
        fail_times: usize,
        attempts: AtomicUsize,
    }

    impl RecordingSender {
        fn new(fail_times: usize) -> Self {
            Self {
                calls: Mutex::new(Vec::new()),
                fail_times,
                attempts: AtomicUsize::new(0),
            }
        }

        fn recorded(&self) -> Vec<(String, String)> {
            self.calls.lock().expect("mutex not poisoned").clone()
        }

        fn attempt_count(&self) -> usize {
            self.attempts.load(Ordering::SeqCst)
        }
    }

    impl Sender for RecordingSender {
        fn send(&self, url: &str, body: &str, _auth: Option<&str>) -> Result<(), String> {
            let n = self.attempts.fetch_add(1, Ordering::SeqCst);
            self.calls
                .lock()
                .expect("mutex not poisoned")
                .push((url.to_string(), body.to_string()));
            if n < self.fail_times {
                Err(format!("transient failure #{n}"))
            } else {
                Ok(())
            }
        }
    }

    #[tokio::test]
    async fn alerter_filters_events_and_retries() {
        let filter_sender = Arc::new(RecordingSender::new(0));
        let configs = vec![
            AlertConfig {
                url: "https://example.test/jobs".to_string(),
                events: vec![EventKind::JobFailed],
                format: Format::Text,
                auth_header_env: None,
            },
            AlertConfig {
                url: "https://example.test/offline".to_string(),
                events: vec![EventKind::PrinterOffline],
                format: Format::Json,
                auth_header_env: None,
            },
        ];

        let alerter = Alerter::start_with_retry_delays(
            configs,
            "site-1".to_string(),
            Arc::clone(&filter_sender) as Arc<dyn Sender>,
            Duration::from_secs(60),
            vec![Duration::from_millis(10), Duration::from_millis(10)],
        );

        alerter.job_failed("p1", "job-42", "timeout");

        let deadline = Instant::now() + Duration::from_secs(2);
        while filter_sender.recorded().is_empty() && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;

        let calls = filter_sender.recorded();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].0, "https://example.test/jobs");
        let parsed: serde_json::Value =
            serde_json::from_str(&calls[0].1).expect("body should be valid JSON");
        assert_eq!(
            parsed,
            serde_json::json!({
                "text": "AnooMark site-1: job job-42 on printer p1 failed: timeout",
            })
        );

        let retry_sender = Arc::new(RecordingSender::new(2));
        let retry_configs = vec![AlertConfig {
            url: "https://example.test/retry".to_string(),
            events: vec![EventKind::JobFailed],
            format: Format::Json,
            auth_header_env: None,
        }];

        let retry_alerter = Alerter::start_with_retry_delays(
            retry_configs,
            "site-1".to_string(),
            Arc::clone(&retry_sender) as Arc<dyn Sender>,
            Duration::from_secs(60),
            vec![Duration::from_millis(10), Duration::from_millis(10)],
        );

        retry_alerter.job_failed("p2", "job-99", "paper jam");

        let retry_deadline = Instant::now() + Duration::from_secs(2);
        while retry_sender.attempt_count() < 3 && Instant::now() < retry_deadline {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;

        assert_eq!(retry_sender.attempt_count(), 3);
        assert_eq!(retry_sender.recorded().len(), 3);
    }
}

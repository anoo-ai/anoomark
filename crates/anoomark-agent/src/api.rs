// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2026 ANOO Intelligence, LLC

//! HTTP API.
//!
//! | Method | Path | Purpose |
//! |---|---|---|
//! | GET | `/` | status page for people, no auth, no secrets or addresses |
//! | GET | `/healthz` | liveness, no auth |
//! | GET | `/v1/printers` | printers and their status |
//! | POST | `/v1/jobs` | submit ZPL or a template + data |
//! | GET | `/v1/jobs/{id}` | job status |
//! | POST | `/v1/connectors/d365/print` | D365 external label service endpoint |
//! | GET | `/v1/audit` | audit records, `?after=<seq>&limit=<n>` |
//! | GET | `/v1/audit/verify` | check the audit log's hash chain |
//!
//! Every `/v1` route requires `Authorization: Bearer <secret>` when a secret
//! is configured.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use anoomark_core::Template;
use anoomark_d365::LabelContent;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, Request, State};
use axum::http::{header, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;
use uuid::Uuid;

use crate::job::{now_ms, Job, JobState, Source};
use crate::queue::{Queue, SubmitError};

/// Largest accepted request body. D365 batches several labels per request.
pub const MAX_BODY: usize = 8 * 1024 * 1024;
/// Largest job after expanding copies.
pub const MAX_JOB: usize = 32 * 1024 * 1024;

/// Shared application state.
pub struct AppState {
    /// The print queue.
    pub queue: Arc<Queue>,
    /// Templates by name.
    pub templates: HashMap<String, Template>,
    /// API secret, if any.
    pub secret: Option<String>,
}

/// An API error rendered as `{"error": "..."}`.
#[derive(Debug)]
pub struct ApiError(StatusCode, String);

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(json!({ "error": self.1 }))).into_response()
    }
}

impl From<SubmitError> for ApiError {
    fn from(e: SubmitError) -> Self {
        match e {
            SubmitError::UnknownPrinter(_) => ApiError(StatusCode::NOT_FOUND, e.to_string()),
            SubmitError::Spool(_) | SubmitError::Audit(_) => {
                ApiError(StatusCode::SERVICE_UNAVAILABLE, e.to_string())
            }
        }
    }
}

fn bad(msg: impl ToString) -> ApiError {
    ApiError(StatusCode::BAD_REQUEST, msg.to_string())
}

/// Compare secrets without leaking length-independent timing.
fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

async fn auth(State(st): State<Arc<AppState>>, req: Request, next: Next) -> Response {
    if let Some(secret) = &st.secret {
        let given = req
            .headers()
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
            .unwrap_or("");
        if !ct_eq(given.trim().as_bytes(), secret.as_bytes()) {
            return ApiError(
                StatusCode::UNAUTHORIZED,
                "missing or invalid bearer token".into(),
            )
            .into_response();
        }
    }
    next.run(req).await
}

/// Build the router.
pub fn router(state: Arc<AppState>) -> Router {
    let v1 = Router::new()
        .route("/printers", get(printers))
        .route("/jobs", post(submit_job))
        .route("/jobs/{id}", get(job_status))
        .route("/connectors/d365/print", post(d365_print))
        .route("/audit", get(audit_records))
        .route("/audit/verify", get(audit_verify))
        .route_layer(middleware::from_fn_with_state(state.clone(), auth));
    Router::new()
        .route("/", get(status_page))
        .route("/healthz", get(|| async { "ok" }))
        .nest("/v1", v1)
        .layer(DefaultBodyLimit::max(MAX_BODY))
        .with_state(state)
}

/// Escape text for HTML.
fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Public status page: agent version, printer names, state and queue depth.
/// Never shows printer addresses, errors, job data or the secret.
async fn status_page(State(st): State<Arc<AppState>>) -> impl IntoResponse {
    let printers = st.queue.printers();
    let queued: usize = printers.iter().map(|(_, s)| s.queued).sum();
    let rows: String = printers
        .iter()
        .map(|(c, s)| {
            format!(
                "<tr><td>{}</td><td class=\"{}\">{}{}</td><td>{}</td></tr>",
                esc(&c.name),
                s.state,
                s.state,
                if s.problems.is_empty() {
                    String::new()
                } else {
                    format!(": {}", s.problems.join(", "))
                },
                s.queued
            )
        })
        .collect();
    let html = format!(
        r#"<!DOCTYPE html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>AnooMark agent</title>
<style>
body{{font-family:system-ui,sans-serif;max-width:40rem;margin:3rem auto;padding:0 1rem;color:#111;background:#fff}}
h1{{font-size:1.4rem;margin:0}} .ok{{display:inline-block;margin:.6rem 0 1.4rem;padding:.2rem .6rem;border:1px solid #111;border-radius:1rem;font-size:.9rem}}
table{{border-collapse:collapse;width:100%}} td,th{{text-align:left;padding:.45rem .3rem;border-bottom:1px solid #ddd}}
.online{{font-weight:600}} .offline{{text-decoration:line-through}} .error{{font-weight:600;color:#b00}} footer{{margin-top:2rem;font-size:.8rem;color:#555}}
@media(prefers-color-scheme:dark){{body{{color:#eee;background:#111}} .ok{{border-color:#eee}} td,th{{border-color:#333}} footer{{color:#aaa}}}}
</style></head><body>
<h1>AnooMark agent</h1>
<div class="ok">&#9679; online &middot; v{version}</div>
<table><tr><th>Printer</th><th>State</th><th>Queued</th></tr>{rows}</table>
<p>{n} printer(s), {queued} job(s) waiting.</p>
<footer>Open-source label control plane by ANOO Intelligence, LLC &middot; <a href="https://github.com/anoo-ai/anoomark">github.com/anoo-ai/anoomark</a> &middot; API under /v1 (token required)</footer>
</body></html>"#,
        version = env!("CARGO_PKG_VERSION"),
        n = printers.len(),
    );
    (
        [(header::CACHE_CONTROL, "no-store")],
        axum::response::Html(html),
    )
}

async fn printers(State(st): State<Arc<AppState>>) -> impl IntoResponse {
    let list: Vec<_> = st
        .queue
        .printers()
        .into_iter()
        .map(|(c, s)| json!({ "name": c.name, "address": c.address, "dpi": c.dpi, "status": s }))
        .collect();
    Json(json!({ "printers": list }))
}

fn job_json(j: &Job) -> serde_json::Value {
    json!({
        "id": j.id, "printer": j.printer, "state": j.state, "attempts": j.attempts,
        "source": j.source, "template": j.template, "created_ms": j.created_ms,
        "last_error": j.last_error, "bytes": j.payload.len(),
    })
}

async fn job_status(
    State(st): State<Arc<AppState>>,
    Path(id): Path<Uuid>,
) -> Result<Json<serde_json::Value>, ApiError> {
    st.queue.job(id).map(|j| Json(job_json(&j))).ok_or_else(|| {
        ApiError(
            StatusCode::NOT_FOUND,
            "no such job (finished jobs are kept for a while only)".into(),
        )
    })
}

/// Body of `POST /v1/jobs`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct JobRequest {
    printer: String,
    #[serde(default)]
    zpl: Option<String>,
    #[serde(default)]
    template: Option<String>,
    #[serde(default)]
    data: BTreeMap<String, String>,
    #[serde(default = "one")]
    copies: u32,
}

fn one() -> u32 {
    1
}

impl AppState {
    fn build(
        &self,
        printer: &str,
        content: LabelContent,
        copies: u32,
        source: Source,
    ) -> Result<Job, ApiError> {
        let cfg = self.queue.printer(printer).ok_or_else(|| {
            ApiError(
                StatusCode::NOT_FOUND,
                format!("unknown printer `{printer}`"),
            )
        })?;
        if !(1..=1000).contains(&copies) {
            return Err(bad("copies must be between 1 and 1000"));
        }
        let (zpl, template) = match content {
            LabelContent::Zpl(z) => {
                if !z.contains("^XA") && !z.contains("^xa") {
                    return Err(bad("ZPL payload has no ^XA label start"));
                }
                (z, None)
            }
            LabelContent::Template { name, variables } => {
                let t = self.templates.get(&name).ok_or_else(|| {
                    ApiError(StatusCode::NOT_FOUND, format!("unknown template `{name}`"))
                })?;
                (t.compile_zpl(&variables, cfg.dpi).map_err(bad)?, Some(name))
            }
        };
        if zpl.len().saturating_mul(copies as usize) > MAX_JOB {
            return Err(ApiError(
                StatusCode::PAYLOAD_TOO_LARGE,
                "label payload times copies is too large".into(),
            ));
        }
        Ok(Job {
            id: Uuid::new_v4(),
            printer: printer.to_string(),
            content_sha256: Some(crate::audit::sha256_hex(zpl.as_bytes())),
            payload: zpl.repeat(copies as usize),
            copies,
            actor: None,
            template_version: None,
            source,
            template,
            created_ms: now_ms(),
            state: JobState::Queued,
            attempts: 0,
            last_error: None,
        })
    }
}

async fn submit_job(
    State(st): State<Arc<AppState>>,
    body: Bytes,
) -> Result<impl IntoResponse, ApiError> {
    let r: JobRequest = serde_json::from_slice(&body).map_err(bad)?;
    let content = match (r.zpl, r.template) {
        (Some(z), None) => LabelContent::Zpl(z),
        (None, Some(name)) => LabelContent::Template {
            name,
            variables: r.data,
        },
        _ => return Err(bad("give exactly one of `zpl` or `template`")),
    };
    let job = st.build(&r.printer, content, r.copies, Source::Api)?;
    let id = st.queue.submit(job)?;
    Ok((
        StatusCode::ACCEPTED,
        Json(json!({ "id": id, "state": "queued" })),
    ))
}

/// D365 counts any HTTP 200 as success, and anything else as a failure it
/// logs. We answer 200 once the job is safely in the spool, not when it has
/// printed, so D365's short operation timeout is never hit by a slow printer.
async fn d365_print(
    State(st): State<Arc<AppState>>,
    body: Bytes,
) -> Result<impl IntoResponse, ApiError> {
    let req = anoomark_d365::parse_print_request(&body).map_err(bad)?;
    let job = st.build(&req.printer, req.content, req.copies, Source::D365)?;
    let id = st.queue.submit(job)?;
    tracing::info!(job = %id, printer = %req.printer, "accepted D365 print request");
    Ok((StatusCode::OK, Json(json!({ "id": id, "state": "queued" }))))
}

/// Query of `GET /v1/audit`.
#[derive(Deserialize)]
struct AuditQuery {
    #[serde(default)]
    after: u64,
    #[serde(default = "hundred")]
    limit: usize,
}

fn hundred() -> usize {
    100
}

async fn audit_records(
    State(st): State<Arc<AppState>>,
    axum::extract::Query(q): axum::extract::Query<AuditQuery>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let path = st.queue.audit().path().to_path_buf();
    let limit = q.limit.clamp(1, 1000);
    let records =
        tokio::task::spawn_blocking(move || crate::audit::read_range(&path, q.after, limit))
            .await
            .map_err(|e| ApiError(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
            .map_err(|e| ApiError(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(json!({ "records": records })))
}

async fn audit_verify(State(st): State<Arc<AppState>>) -> Json<serde_json::Value> {
    let st2 = st.clone();
    let res = tokio::task::spawn_blocking(move || st2.queue.audit().check()).await;
    match res {
        Ok(Ok(r)) => Json(json!({ "ok": true, "records": r.records, "last_hash": r.last_hash })),
        Ok(Err(e)) => Json(json!({ "ok": false, "error": e.to_string() })),
        Err(e) => Json(json!({ "ok": false, "error": e.to_string() })),
    }
}

#[cfg(test)]
mod tests {
    use super::ct_eq;

    #[test]
    fn constant_time_eq() {
        assert!(ct_eq(b"abc", b"abc"));
        assert!(!ct_eq(b"abc", b"abd"));
        assert!(!ct_eq(b"abc", b"ab"));
    }
}

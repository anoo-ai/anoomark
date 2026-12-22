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
//! | GET | `/v1/audit` | audit records, `?after=<seq>&limit=<n>` (role `audit`) |
//! | GET | `/v1/audit/verify` | check the audit log's hash chain (role `audit`) |
//! | GET | `/preview` | label review page for people (the page asks for a token) |
//! | POST | `/v1/preview` | render a template version with sample data to SVG |
//! | GET | `/v1/me` | the calling user and their roles |
//! | GET | `/v1/site` | this agent's site name, version and printers |
//! | GET | `/v1/fleet` | this agent and its `[[fleet]]` peers |
//! | GET | `/fleet` | fleet page for people (the page asks for a token) |
//! | GET | `/v1/failover` | failover role and mode |
//! | POST | `/v1/failover/takeover` | standby takes over printing from a stopped primary (role `admin`) |
//! | POST | `/v1/failover/release` | hand printing back to the primary (standby, role `admin`) |
//! | POST | `/v1/replica/jobs`, `/v1/replica/heartbeat` | from the primary to its standby (role `replicate`) |
//! | GET | `/v1/templates` | templates and their approved version |
//! | GET | `/v1/templates/{name}` | a template's versions |
//! | GET | `/v1/templates/{name}/versions/{v}` | one version's JSON and approval record |
//! | POST | `/v1/templates/{name}/versions` | new draft, body is the template JSON, `?note=` (role `edit`) |
//! | POST | `/v1/templates/{name}/versions/{v}/approve` | approve a draft, `{"note", "data", "dpi", "override_check"}` (role `approve`, not its author); runs the [label check](crate::api#label-check-on-approval) first |
//! | POST | `/v1/templates/{name}/versions/{v}/reject` | reject a draft (role `approve`, or its author) |
//!
//! Every `/v1` route requires `Authorization: Bearer <token>` once users or
//! a shared secret are configured. See [`crate::users`] for roles.
//!
//! # Label check on approval
//!
//! Approving a draft first renders it with sample data (the body's `data`,
//! else each field's default, else a placeholder) and runs the preflight
//! check from `anoomark-check`: barcodes read back, quiet zones, edges, bar
//! widths, GS1 data. If the check finds errors the approval is refused with
//! 409 and the report, unless the body sets `"override_check": true` and a
//! note says why. The result goes into the audit record either way. If the
//! sample data does not fit the template, the check is skipped and the
//! audit record says so; `/v1/preview` shows the same report.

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

use crate::audit::Entry;
use crate::job::{now_ms, Job, JobState, Source};
use crate::queue::{Queue, SubmitError};
use crate::store::{StoreError, TemplateStore};
use crate::users::{Role, User, Users};
use axum::Extension;

/// Largest accepted request body. D365 batches several labels per request.
pub const MAX_BODY: usize = 8 * 1024 * 1024;
/// Largest job after expanding copies.
pub const MAX_JOB: usize = 32 * 1024 * 1024;

/// Shared application state.
pub struct AppState {
    /// The print queue.
    pub queue: Arc<Queue>,
    /// Fixed templates from `templates_dir`, by name. Used when the
    /// versioned store has no approved version of that name.
    pub templates: HashMap<String, Template>,
    /// Versioned templates with approvals.
    pub store: TemplateStore,
    /// Who may call the API.
    pub users: Users,
    /// This agent's site name.
    pub site: String,
    /// Other agents in the fleet view.
    pub fleet: Vec<crate::fleet::FleetPeer>,
    /// Failover pair state, if configured.
    pub failover: Option<Arc<crate::failover::Failover>>,
}

impl AppState {
    /// Whether this agent accepts new jobs (always, without failover).
    fn active(&self) -> bool {
        self.failover
            .as_ref()
            .is_none_or(|f| f.mode() == crate::failover::Mode::Active)
    }

    fn refuse_if_passive(&self) -> Result<(), ApiError> {
        if self.active() {
            Ok(())
        } else {
            Err(ApiError(
                StatusCode::SERVICE_UNAVAILABLE,
                "this agent is not the active one of its failover pair; send jobs to the other agent".into(),
            ))
        }
    }

    fn role_label(&self) -> String {
        self.failover
            .as_ref()
            .map_or_else(|| "agent".to_string(), |f| f.describe())
    }

    /// Submit a job and, on a failover primary, copy it to the standby.
    async fn accept(&self, job: Job) -> Result<Uuid, ApiError> {
        self.refuse_if_passive()?;
        let copy = self.failover.as_ref().map(|f| (f.clone(), job.clone()));
        let id = self.queue.submit(job)?;
        if let Some((f, job)) = copy {
            let _ = tokio::task::spawn_blocking(move || f.replicate_now(&job)).await;
        }
        Ok(id)
    }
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

impl From<StoreError> for ApiError {
    fn from(e: StoreError) -> Self {
        let code = match &e {
            StoreError::InvalidName(_) | StoreError::Invalid(_) => StatusCode::BAD_REQUEST,
            StoreError::TooLarge => StatusCode::PAYLOAD_TOO_LARGE,
            StoreError::NotFound { .. } => StatusCode::NOT_FOUND,
            StoreError::NotDraft { .. } | StoreError::Stale { .. } => StatusCode::CONFLICT,
            StoreError::SelfApproval => StatusCode::FORBIDDEN,
            StoreError::Tampered { .. } => StatusCode::INTERNAL_SERVER_ERROR,
            StoreError::Io(_) => StatusCode::SERVICE_UNAVAILABLE,
        };
        ApiError(code, e.to_string())
    }
}

/// Refuse unless `user` has `role`.
fn need(user: &User, role: Role) -> Result<(), ApiError> {
    if user.can(role) {
        Ok(())
    } else {
        Err(ApiError(
            StatusCode::FORBIDDEN,
            format!("user `{}` lacks the `{}` role", user.name, role_name(role)),
        ))
    }
}

fn role_name(r: Role) -> &'static str {
    match r {
        Role::Print => "print",
        Role::Edit => "edit",
        Role::Approve => "approve",
        Role::Audit => "audit",
        Role::Replicate => "replicate",
        Role::Admin => "admin",
    }
}

fn bad(msg: impl ToString) -> ApiError {
    ApiError(StatusCode::BAD_REQUEST, msg.to_string())
}

/// Without credentials the agent listens on loopback only, but a web page
/// open in a browser on the same PC could still reach it. Refuse requests
/// that name another host (DNS rebinding) and writes that are not JSON
/// (a cross-site form or `text/plain` post needs no CORS preflight).
fn open_mode_refusal(req: &Request) -> Option<&'static str> {
    let host = req
        .headers()
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let name = if let Some(rest) = host.strip_prefix('[') {
        rest.split(']').next().unwrap_or("")
    } else {
        host.split(':').next().unwrap_or("")
    };
    if !matches!(name, "localhost" | "127.0.0.1" | "::1") {
        return Some(
            "without users or a secret the API answers only requests addressed to localhost",
        );
    }
    if req.method() != axum::http::Method::GET {
        let json = req
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| {
                v.trim_start()
                    .to_ascii_lowercase()
                    .starts_with("application/json")
            });
        if !json {
            return Some("without users or a secret, requests that change something must be Content-Type: application/json");
        }
    }
    None
}

async fn auth(State(st): State<Arc<AppState>>, mut req: Request, next: Next) -> Response {
    if st.users.is_open() {
        if let Some(why) = open_mode_refusal(&req) {
            return ApiError(StatusCode::FORBIDDEN, why.into()).into_response();
        }
    }
    let given = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "));
    let Some(user) = st.users.authenticate(given) else {
        return ApiError(
            StatusCode::UNAUTHORIZED,
            "missing or invalid bearer token".into(),
        )
        .into_response();
    };
    req.extensions_mut().insert(user);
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
        .route("/me", get(me))
        .route("/site", get(site))
        .route("/failover", get(failover_status))
        .route("/failover/release", post(failover_release))
        .route("/failover/takeover", post(failover_takeover))
        .route(
            "/replica/jobs",
            post(replica_job).layer(DefaultBodyLimit::max(crate::failover::MAX_REPLICA)),
        )
        .route("/replica/heartbeat", post(replica_heartbeat))
        .route("/fleet", get(fleet))
        .route("/preview", post(preview))
        .route("/templates", get(list_templates))
        .route("/templates/{name}", get(template_versions))
        .route("/templates/{name}/versions", post(create_draft))
        .route(
            "/templates/{name}/versions/{version}",
            get(template_version),
        )
        .route(
            "/templates/{name}/versions/{version}/approve",
            post(approve_version),
        )
        .route(
            "/templates/{name}/versions/{version}/reject",
            post(reject_version),
        )
        .route_layer(middleware::from_fn_with_state(state.clone(), auth));
    Router::new()
        .route("/", get(status_page))
        .route("/healthz", get(healthz))
        .route("/preview", get(preview_page))
        .route("/preview.js", get(preview_js))
        .route("/fleet", get(fleet_page))
        .route("/fleet.js", get(fleet_js))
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
<footer>Open-source label control plane by ANOO Intelligence, LLC &middot; <a href="https://github.com/anoo-ai/anoomark">github.com/anoo-ai/anoomark</a> &middot; <a href="https://github.com/anoo-ai/anoomark/blob/main/LICENSE">GNU AGPL v3</a>, no warranty &middot; API under /v1 (token required)</footer>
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
        user: &User,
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
        let (zpl, template, template_version) = match content {
            LabelContent::Zpl(z) => {
                if !z.contains("^XA") && !z.contains("^xa") {
                    return Err(bad("ZPL payload has no ^XA label start"));
                }
                (z, None, None)
            }
            LabelContent::Template { name, variables } => {
                // Only an approved version prints. A fixed file template of
                // the same name is used until the first version is approved.
                if let Some(a) = self.store.approved(&name) {
                    let zpl = a.template.compile_zpl(&variables, cfg.dpi).map_err(bad)?;
                    (zpl, Some(name), Some(a.version))
                } else if let Some(t) = self.templates.get(&name) {
                    (
                        t.compile_zpl(&variables, cfg.dpi).map_err(bad)?,
                        Some(name),
                        None,
                    )
                } else if self.store.versions(&name).is_some() {
                    return Err(ApiError(
                        StatusCode::CONFLICT,
                        format!("template `{name}` has no approved version yet"),
                    ));
                } else {
                    return Err(ApiError(
                        StatusCode::NOT_FOUND,
                        format!("unknown template `{name}`"),
                    ));
                }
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
            actor: Some(user.name.clone()),
            template_version,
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
    Extension(user): Extension<User>,
    body: Bytes,
) -> Result<impl IntoResponse, ApiError> {
    need(&user, Role::Print)?;
    let r: JobRequest = serde_json::from_slice(&body).map_err(bad)?;
    let content = match (r.zpl, r.template) {
        (Some(z), None) => LabelContent::Zpl(z),
        (None, Some(name)) => LabelContent::Template {
            name,
            variables: r.data,
        },
        _ => return Err(bad("give exactly one of `zpl` or `template`")),
    };
    let job = st.build(&user, &r.printer, content, r.copies, Source::Api)?;
    let id = st.accept(job).await?;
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
    Extension(user): Extension<User>,
    body: Bytes,
) -> Result<impl IntoResponse, ApiError> {
    need(&user, Role::Print)?;
    let req = anoomark_d365::parse_print_request(&body).map_err(bad)?;
    let job = st.build(&user, &req.printer, req.content, req.copies, Source::D365)?;
    let id = st.accept(job).await?;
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
    Extension(user): Extension<User>,
    axum::extract::Query(q): axum::extract::Query<AuditQuery>,
) -> Result<Json<serde_json::Value>, ApiError> {
    need(&user, Role::Audit)?;
    let path = st.queue.audit().path().to_path_buf();
    let limit = q.limit.clamp(1, 1000);
    let records =
        tokio::task::spawn_blocking(move || crate::audit::read_range(&path, q.after, limit))
            .await
            .map_err(|e| ApiError(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
            .map_err(|e| ApiError(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(json!({ "records": records })))
}

async fn audit_verify(
    State(st): State<Arc<AppState>>,
    Extension(user): Extension<User>,
) -> Result<Json<serde_json::Value>, ApiError> {
    need(&user, Role::Audit)?;
    let st2 = st.clone();
    let res = tokio::task::spawn_blocking(move || st2.queue.audit().check()).await;
    Ok(match res {
        Ok(Ok(r)) => Json(json!({ "ok": true, "records": r.records, "last_hash": r.last_hash })),
        Ok(Err(e)) => Json(json!({ "ok": false, "error": e.to_string() })),
        Err(e) => Json(json!({ "ok": false, "error": e.to_string() })),
    })
}

/// The review page. It holds no data; it calls `/v1` with the token the
/// person types in. Strict CSP: no inline or third-party scripts.
const PREVIEW_CSP: &str = "default-src 'self'; img-src 'self' blob: data:; style-src 'self' 'unsafe-inline'; script-src 'self'; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'";

async fn preview_page() -> impl IntoResponse {
    (
        [
            (header::CONTENT_SECURITY_POLICY, PREVIEW_CSP),
            (header::CACHE_CONTROL, "no-store"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::REFERRER_POLICY, "no-referrer"),
        ],
        axum::response::Html(include_str!("../web/preview.html")),
    )
}

async fn preview_js() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "text/javascript; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        include_str!("../web/preview.js"),
    )
}

/// Body of `POST /v1/preview`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PreviewRequest {
    template: String,
    /// A stored version; without it, the version that prints today.
    #[serde(default)]
    version: Option<u32>,
    #[serde(default)]
    data: BTreeMap<String, String>,
    #[serde(default = "default_dpi")]
    dpi: u32,
}

fn default_dpi() -> u32 {
    203
}

async fn preview(
    State(st): State<Arc<AppState>>,
    Json(r): Json<PreviewRequest>,
) -> Result<Json<serde_json::Value>, ApiError> {
    if !matches!(r.dpi, 152 | 203 | 300 | 600) {
        return Err(bad("dpi must be 152, 203, 300 or 600"));
    }
    let template = match r.version {
        Some(v) => {
            let (_, text) = st.store.get(&r.template, v).ok_or_else(|| {
                ApiError(
                    StatusCode::NOT_FOUND,
                    format!("no version {v} of `{}`", r.template),
                )
            })?;
            Template::from_json(&text)
                .map_err(|e| ApiError(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        }
        None => match st.store.approved(&r.template) {
            Some(a) => a.template,
            None => st.templates.get(&r.template).cloned().ok_or_else(|| {
                ApiError(
                    StatusCode::NOT_FOUND,
                    format!("`{}` has no approved or fixed template", r.template),
                )
            })?,
        },
    };
    let (width_mm, height_mm) = (template.width_mm, template.height_mm);
    let dpi = r.dpi;
    let out = tokio::task::spawn_blocking(move || {
        let zpl = template.compile_zpl(&r.data, dpi).map_err(bad)?;
        let label = anoomark_zpl::render(&zpl, dpi);
        let warnings: Vec<String> = label
            .warnings
            .iter()
            .map(|w| format!("^{}: {}", w.command.trim_start_matches('^'), w.message))
            .collect();
        let check = anoomark_check::check(&label);
        Ok::<_, ApiError>(json!({
            "svg": label.to_svg(), "zpl": zpl, "warnings": warnings,
            "width_mm": width_mm, "height_mm": height_mm, "check": check,
        }))
    })
    .await
    .map_err(|e| ApiError(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))??;
    Ok(Json(out))
}

async fn site(State(st): State<Arc<AppState>>) -> Json<crate::fleet::SiteSummary> {
    Json(crate::fleet::local_summary(
        &st.site,
        &st.role_label(),
        &st.queue,
    ))
}

async fn fleet(State(st): State<Arc<AppState>>) -> Json<serde_json::Value> {
    let local = crate::fleet::local_summary(&st.site, &st.role_label(), &st.queue);
    let agents = crate::fleet::collect(local, &st.fleet).await;
    Json(json!({ "generated_ms": now_ms(), "agents": agents }))
}

const FLEET_CSP: &str = "default-src 'self'; style-src 'self' 'unsafe-inline'; script-src 'self'; connect-src 'self'; img-src 'self' data:; frame-ancestors 'none'; base-uri 'none'; form-action 'none'";

async fn fleet_page() -> impl IntoResponse {
    (
        [
            (header::CONTENT_SECURITY_POLICY, FLEET_CSP),
            (header::CACHE_CONTROL, "no-store"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::REFERRER_POLICY, "no-referrer"),
        ],
        axum::response::Html(include_str!("../web/fleet.html")),
    )
}

async fn fleet_js() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "text/javascript; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        include_str!("../web/fleet.js"),
    )
}

/// Liveness for people and load balancers: 200 when this agent takes
/// jobs, 503 when it is the passive half of a failover pair.
async fn healthz(State(st): State<Arc<AppState>>) -> Response {
    if st.active() {
        "ok".into_response()
    } else {
        (StatusCode::SERVICE_UNAVAILABLE, "standby").into_response()
    }
}

fn no_failover() -> ApiError {
    ApiError(
        StatusCode::NOT_FOUND,
        "failover is not configured on this agent".into(),
    )
}

async fn failover_status(
    State(st): State<Arc<AppState>>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let f = st.failover.as_ref().ok_or_else(no_failover)?;
    Ok(Json(f.status()))
}

/// Query of `POST /v1/failover/release`.
#[derive(Deserialize)]
struct ReleaseQuery {
    #[serde(default)]
    force: bool,
}

async fn failover_takeover(
    State(st): State<Arc<AppState>>,
    Extension(user): Extension<User>,
    axum::extract::Query(q): axum::extract::Query<ReleaseQuery>,
) -> Result<Json<serde_json::Value>, ApiError> {
    need(&user, Role::Admin)?;
    let f = st.failover.clone().ok_or_else(no_failover)?;
    let queue = st.queue.clone();
    let force = q.force;
    let n = tokio::task::spawn_blocking(move || f.take_over(&queue, force))
        .await
        .map_err(|e| ApiError(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .map_err(|e| ApiError(StatusCode::CONFLICT, e))?;
    tracing::warn!(user = %user.name, force, "failover: an administrator took over; {n} job(s) taken over");
    let f = st.failover.as_ref().ok_or_else(no_failover)?;
    Ok(Json(f.status()))
}

async fn failover_release(
    State(st): State<Arc<AppState>>,
    Extension(user): Extension<User>,
    axum::extract::Query(q): axum::extract::Query<ReleaseQuery>,
) -> Result<Json<serde_json::Value>, ApiError> {
    need(&user, Role::Admin)?;
    let f = st.failover.as_ref().ok_or_else(no_failover)?;
    let force = q.force;
    f.release(&st.queue, force)
        .map_err(|e| ApiError(StatusCode::CONFLICT, e))?;
    tracing::warn!(user = %user.name, "failover: standby released by an administrator");
    Ok(Json(f.status()))
}

async fn replica_job(
    State(st): State<Arc<AppState>>,
    Extension(user): Extension<User>,
    Json(job): Json<Job>,
) -> Result<Json<serde_json::Value>, ApiError> {
    need(&user, Role::Replicate)?;
    let f = st.failover.clone().ok_or_else(no_failover)?;
    if f.role() != crate::failover::PairRole::Standby {
        return Err(bad("this agent is not a standby"));
    }
    if st.queue.printer(&job.printer).is_none() {
        return Err(bad(format!(
            "no printer `{}` on this standby; configure the same printers on both agents",
            job.printer
        )));
    }
    let st2 = st.clone();
    let replicator = user.name.clone();
    tokio::task::spawn_blocking(move || {
        f.store_replica(&job)?;
        // Who sent the copy, next to who asked for the job on the primary.
        st2.queue
            .record_event(
                "job_replicated",
                &job,
                Some(format!("copy from `{replicator}`")),
            )
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| ApiError(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    .map_err(|e| ApiError(StatusCode::CONFLICT, e))?;
    Ok(Json(json!({ "stored": true })))
}

async fn replica_heartbeat(
    State(st): State<Arc<AppState>>,
    Extension(user): Extension<User>,
    Json(hb): Json<crate::failover::Heartbeat>,
) -> Result<Json<crate::failover::HeartbeatReply>, ApiError> {
    need(&user, Role::Replicate)?;
    let f = st.failover.clone().ok_or_else(no_failover)?;
    if f.role() != crate::failover::PairRole::Standby {
        return Err(bad("this agent is not a standby"));
    }
    let reply = tokio::task::spawn_blocking(move || f.heartbeat(&hb))
        .await
        .map_err(|e| ApiError(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(reply))
}

async fn me(Extension(user): Extension<User>) -> Json<User> {
    Json(user)
}

async fn list_templates(State(st): State<Arc<AppState>>) -> Json<serde_json::Value> {
    let mut out: BTreeMap<String, serde_json::Value> = BTreeMap::new();
    for (name, t) in &st.templates {
        out.insert(
            name.clone(),
            json!({
                "name": name, "source": "file", "approved_version": null,
                "latest_version": null, "drafts": [], "fields": t.fields,
            }),
        );
    }
    for name in st.store.names() {
        let versions = st.store.versions(&name).unwrap_or_default();
        let approved = st.store.approved(&name).map(|a| a.version);
        let drafts: Vec<u32> = versions
            .iter()
            .filter(|m| m.state == crate::store::VersionState::Draft)
            .map(|m| m.version)
            .collect();
        // A store template replaces a file template of the same name once
        // a version is approved.
        let source = if approved.is_none() && st.templates.contains_key(&name) {
            "file"
        } else {
            "store"
        };
        out.insert(
            name.clone(),
            json!({
                "name": name, "source": source, "approved_version": approved,
                "latest_version": versions.last().map(|m| m.version), "drafts": drafts,
            }),
        );
    }
    Json(json!({ "templates": out.into_values().collect::<Vec<_>>() }))
}

async fn template_versions(
    State(st): State<Arc<AppState>>,
    Path(name): Path<String>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let versions = st.store.versions(&name).ok_or_else(|| {
        ApiError(
            StatusCode::NOT_FOUND,
            format!("no versioned template `{name}`"),
        )
    })?;
    let approved = st.store.approved(&name).map(|a| a.version);
    Ok(Json(
        json!({ "name": name, "approved_version": approved, "versions": versions }),
    ))
}

async fn template_version(
    State(st): State<Arc<AppState>>,
    Path((name, version)): Path<(String, u32)>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let (meta, text) = st.store.get(&name, version).ok_or_else(|| {
        ApiError(
            StatusCode::NOT_FOUND,
            format!("no version {version} of `{name}`"),
        )
    })?;
    let template: serde_json::Value = serde_json::from_str(&text)
        .map_err(|e| ApiError(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(
        json!({ "name": name, "meta": meta, "template": template }),
    ))
}

/// Query of `POST /v1/templates/{name}/versions`.
#[derive(Deserialize)]
struct DraftQuery {
    #[serde(default)]
    note: Option<String>,
}

/// Body of approve and reject.
#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct ReviewBody {
    #[serde(default)]
    note: Option<String>,
    /// Sample data for the label check (approve only).
    #[serde(default)]
    data: Option<BTreeMap<String, String>>,
    /// Resolution for the label check (approve only), default 203.
    #[serde(default)]
    dpi: Option<u32>,
    /// Approve although the label check found errors; needs a note.
    #[serde(default)]
    override_check: bool,
}

/// What the label check said about a draft at approval.
enum ApprovalCheck {
    Ran(anoomark_check::Report),
    /// The sample data did not fit the template, so nothing was rendered.
    Skipped(String),
}

impl ApprovalCheck {
    fn summary(&self) -> String {
        match self {
            ApprovalCheck::Skipped(why) => format!("check skipped: {why}"),
            ApprovalCheck::Ran(r) => {
                let codes = |sev| {
                    let mut c: Vec<&str> = r
                        .findings
                        .iter()
                        .filter(|f| f.severity == sev)
                        .map(|f| f.code)
                        .collect();
                    c.dedup();
                    c.join(", ")
                };
                let mut s = if r.passed() {
                    format!("check passed at {} dpi", r.dpi)
                } else {
                    format!(
                        "check found {} error(s) at {} dpi ({})",
                        r.errors(),
                        r.dpi,
                        codes(anoomark_check::Severity::Error)
                    )
                };
                if r.warnings() > 0 {
                    s.push_str(&format!(
                        ", {} warning(s) ({})",
                        r.warnings(),
                        codes(anoomark_check::Severity::Warning)
                    ));
                }
                s
            }
        }
    }

    fn json(&self) -> serde_json::Value {
        match self {
            ApprovalCheck::Ran(r) => json!(r),
            ApprovalCheck::Skipped(why) => json!({ "skipped": why }),
        }
    }
}

/// A value for a field the reviewer gave no data for, the same one the
/// review page starts with.
fn sample_value(f: &anoomark_core::FieldDef) -> String {
    if let Some(d) = f.default.as_deref().filter(|d| !d.is_empty()) {
        return d.to_string();
    }
    if f.date.is_some() {
        return "2027-12-31".to_string();
    }
    let base = if f.numeric { "0123456789" } else { "SAMPLE" };
    match f.max_length {
        Some(n) if n > 0 => base.chars().take(n).collect(),
        _ => base.to_string(),
    }
}

/// Render a stored version with sample data and run the preflight check.
fn check_version(text: &str, data: Option<BTreeMap<String, String>>, dpi: u32) -> ApprovalCheck {
    let template = match Template::from_json(text) {
        Ok(t) => t,
        Err(e) => return ApprovalCheck::Skipped(e.to_string()),
    };
    let mut values = data.unwrap_or_default();
    for f in &template.fields {
        if !values.contains_key(&f.name) {
            values.insert(f.name.clone(), sample_value(f));
        }
    }
    match template.compile_zpl(&values, dpi) {
        Ok(zpl) => ApprovalCheck::Ran(anoomark_check::check_zpl(&zpl, dpi)),
        Err(e) => ApprovalCheck::Skipped(format!("the sample data does not fit the template: {e}")),
    }
}

fn short_note(note: Option<String>) -> Result<Option<String>, ApiError> {
    match note {
        Some(n) if n.chars().count() > 1000 => Err(bad("note is longer than 1000 characters")),
        Some(n) if n.trim().is_empty() => Ok(None),
        n => Ok(n),
    }
}

impl AppState {
    /// Audit a template event. Errors are returned so the caller can
    /// report them; the store change itself has already happened.
    fn audit_template(
        &self,
        event: &str,
        user: &User,
        name: &str,
        meta: &crate::store::VersionMeta,
        detail: Option<String>,
    ) -> Result<(), ApiError> {
        let entry = Entry {
            event: event.into(),
            actor: Some(user.name.clone()),
            template: Some(name.into()),
            version: Some(meta.version),
            content_sha256: Some(meta.sha256.clone()),
            detail,
            ..Default::default()
        };
        self.queue
            .audit()
            .append(entry, now_ms())
            .map(|_| ())
            .map_err(|e| {
                tracing::error!(template = name, version = meta.version, "{event} saved but not audited: {e}");
                ApiError(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("the change was saved (version {}), but the audit log could not record it: {e}", meta.version),
                )
            })
    }
}

async fn create_draft(
    State(st): State<Arc<AppState>>,
    Extension(user): Extension<User>,
    Path(name): Path<String>,
    axum::extract::Query(q): axum::extract::Query<DraftQuery>,
    body: Bytes,
) -> Result<impl IntoResponse, ApiError> {
    need(&user, Role::Edit)?;
    let note = short_note(q.note)?;
    let text = std::str::from_utf8(&body).map_err(|_| bad("template is not UTF-8"))?;
    let st2 = st.clone();
    let (name2, text, author, note2) = (
        name.clone(),
        text.to_string(),
        user.name.clone(),
        note.clone(),
    );
    let meta = tokio::task::spawn_blocking(move || {
        st2.store
            .create_draft(&name2, &text, &author, note2, now_ms())
    })
    .await
    .map_err(|e| ApiError(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))??;
    st.audit_template("template_draft_created", &user, &name, &meta, note)?;
    Ok((
        StatusCode::CREATED,
        Json(json!({ "name": name, "meta": meta })),
    ))
}

async fn review(
    st: Arc<AppState>,
    user: User,
    name: String,
    version: u32,
    body: Bytes,
    approve: bool,
) -> Result<Response, ApiError> {
    let b: ReviewBody = if body.is_empty() {
        ReviewBody::default()
    } else {
        serde_json::from_slice(&body).map_err(bad)?
    };
    let note = short_note(b.note)?;
    let mut check = None;
    if approve {
        need(&user, Role::Approve)?;
        let dpi = b.dpi.unwrap_or(203);
        if !matches!(dpi, 152 | 203 | 300 | 600) {
            return Err(bad("dpi must be 152, 203, 300 or 600"));
        }
        let (meta, text) = st.store.get(&name, version).ok_or_else(|| {
            ApiError(
                StatusCode::NOT_FOUND,
                format!("no version {version} of `{name}`"),
            )
        })?;
        if meta.author == user.name {
            return Err(StoreError::SelfApproval.into());
        }
        // Only drafts are checked; the store refuses anything else below.
        if meta.state == crate::store::VersionState::Draft {
            let data = b.data;
            let c = tokio::task::spawn_blocking(move || check_version(&text, data, dpi))
                .await
                .map_err(|e| ApiError(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
            if let ApprovalCheck::Ran(r) = &c {
                if !r.passed() {
                    if !b.override_check {
                        let first: Vec<&str> = r
                            .findings
                            .iter()
                            .filter(|f| f.severity == anoomark_check::Severity::Error)
                            .map(|f| f.message.as_str())
                            .take(3)
                            .collect();
                        let msg = format!(
                        "the label check found {} error(s) on version {version}: {}. Fix the template, or approve anyway with \"override_check\": true and a note saying why",
                        r.errors(),
                        first.join("; ")
                    );
                        return Ok((
                            StatusCode::CONFLICT,
                            Json(json!({ "error": msg, "check": c.json() })),
                        )
                            .into_response());
                    }
                    if note.is_none() {
                        return Err(bad(
                            "approving despite label check errors needs a note saying why",
                        ));
                    }
                }
            }
            check = Some(c);
        }
    } else if !user.can(Role::Approve) {
        // Authors may withdraw their own drafts.
        let author = st.store.get(&name, version).map(|(m, _)| m.author);
        if author.as_deref() != Some(user.name.as_str()) {
            need(&user, Role::Approve)?;
        }
    }
    let st2 = st.clone();
    let (name2, reviewer, note2) = (name.clone(), user.name.clone(), note.clone());
    let (meta, superseded) = tokio::task::spawn_blocking(move || {
        if approve {
            st2.store
                .approve(&name2, version, &reviewer, note2, now_ms())
        } else {
            st2.store
                .reject(&name2, version, &reviewer, note2, now_ms())
                .map(|m| (m, None))
        }
    })
    .await
    .map_err(|e| ApiError(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))??;
    let event = if approve {
        "template_approved"
    } else {
        "template_rejected"
    };
    let detail = match (&check, note) {
        (Some(c), Some(n)) => Some(format!("{n} [{}]", c.summary())),
        (Some(c), None) => Some(c.summary()),
        (None, n) => n,
    };
    st.audit_template(event, &user, &name, &meta, detail)?;
    let mut out = json!({ "name": name, "meta": meta, "superseded_version": superseded });
    if let Some(c) = &check {
        out["check"] = c.json();
    }
    Ok(Json(out).into_response())
}

async fn approve_version(
    State(st): State<Arc<AppState>>,
    Extension(user): Extension<User>,
    Path((name, version)): Path<(String, u32)>,
    body: Bytes,
) -> Result<Response, ApiError> {
    review(st, user, name, version, body, true).await
}

async fn reject_version(
    State(st): State<Arc<AppState>>,
    Extension(user): Extension<User>,
    Path((name, version)): Path<(String, u32)>,
    body: Bytes,
) -> Result<Response, ApiError> {
    review(st, user, name, version, body, false).await
}

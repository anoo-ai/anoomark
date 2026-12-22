// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2026 ANOO Intelligence, LLC

//! End-to-end tests: HTTP API → spool → queue → fake TCP printer.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use anoomark_agent::config::{Config, PrinterConfig};
use anoomark_agent::{api, build};
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use tokio::io::AsyncReadExt;
use tokio::net::TcpListener;
use tower::ServiceExt;

const SECRET: &str = "test-secret";

/// A fake printer that records every connection's bytes.
async fn fake_printer(listener: TcpListener) -> Arc<Mutex<Vec<String>>> {
    let got = Arc::new(Mutex::new(Vec::new()));
    let g = got.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut s, _)) = listener.accept().await else {
                break;
            };
            let mut buf = Vec::new();
            let _ = s.read_to_end(&mut buf).await;
            g.lock()
                .unwrap()
                .push(String::from_utf8_lossy(&buf).into_owned());
        }
    });
    got
}

fn config(dir: &std::path::Path, address: String) -> Config {
    let templates = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/templates");
    Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        spool_dir: dir.join("spool"),
        templates_dir: Some(templates.into()),
        auth_secret_env: "UNUSED".into(),
        max_attempts: 0,
        give_up_after_mins: 0,
        status_interval_secs: 0,
        tls: None,
        auth_secret_file: None,
        audit_file: dir.join("audit.jsonl"),
        template_store: dir.join("template-store"),
        backup_dir: dir.join("backups"),
        users: Vec::new(),
        site: "test".into(),
        alerts: Vec::new(),
        alert_grace_secs: 60,
        fleet: Vec::new(),
        failover: None,
        printers: vec![PrinterConfig {
            name: "DOCK-01".into(),
            address,
            dpi: 203,
            status_check: false,
        }],
    }
}

async fn call(
    app: &axum::Router,
    method: &str,
    uri: &str,
    body: &str,
    auth: bool,
) -> (StatusCode, serde_json::Value) {
    let mut req = Request::builder()
        .method(method)
        .uri(uri)
        .header("content-type", "application/json");
    if auth {
        req = req.header("authorization", format!("Bearer {SECRET}"));
    }
    let resp = app
        .clone()
        .oneshot(req.body(Body::from(body.to_string())).unwrap())
        .await
        .unwrap();
    let status = resp.status();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null),
    )
}

async fn wait_for<F: Fn() -> bool>(f: F) {
    for _ in 0..200 {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("condition not met in time");
}

#[tokio::test]
async fn auth_is_required() {
    let dir = tempfile::tempdir().unwrap();
    let state = build(
        &config(dir.path(), "127.0.0.1:1".into()),
        Some(SECRET.into()),
    )
    .unwrap();
    let app = api::router(state);
    let (s, _) = call(&app, "GET", "/v1/printers", "", false).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let (s, body) = call(&app, "GET", "/v1/printers", "", true).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(body["printers"][0]["name"], "DOCK-01");
    let (s, _) = call(&app, "GET", "/healthz", "", false).await;
    assert_eq!(s, StatusCode::OK);

    // Status page: public, names the printer, never leaks its address or the secret.
    let res = app
        .clone()
        .oneshot(Request::get("/").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let html =
        String::from_utf8(res.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap();
    assert!(html.contains("AnooMark agent") && html.contains("DOCK-01"));
    assert!(!html.contains("127.0.0.1") && !html.contains(SECRET));
}

#[tokio::test]
async fn d365_zpl_request_prints() {
    let dir = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let got = fake_printer(listener).await;
    let app = api::router(build(&config(dir.path(), addr), Some(SECRET.into())).unwrap());

    let body = anoomark_d365::simulate(&anoomark_d365::Simulation {
        operation_body: anoomark_d365::ZPL_OPERATION_BODY.into(),
        layout: "^XA^FO50,50^A0N,40,40^FD$LicensePlateId$^FS^XZ".into(),
        fields: [("LicensePlateId".to_string(), "LP-0001".to_string())].into(),
        printer: "DOCK-01".into(),
        secret: SECRET.into(),
    });
    let (s, resp) = call(&app, "POST", "/v1/connectors/d365/print", &body, true).await;
    assert_eq!(s, StatusCode::OK, "{resp}");
    wait_for(|| !got.lock().unwrap().is_empty()).await;
    assert_eq!(
        got.lock().unwrap()[0],
        "^XA^FO50,50^A0N,40,40^FDLP-0001^FS^XZ"
    );

    let id = resp["id"].as_str().unwrap().to_string();
    let (_, job) = call(&app, "GET", &format!("/v1/jobs/{id}"), "", true).await;
    assert_eq!(job["state"], "done");
    assert_eq!(job["source"], "d365");
    // Printed jobs leave the spool.
    wait_for(|| {
        std::fs::read_dir(dir.path().join("spool"))
            .unwrap()
            .filter(|e| e.as_ref().unwrap().path().is_file())
            .count()
            == 0
    })
    .await;

    // The audit trail has the job, accepted then printed, with the hash of
    // the exact label bytes, and its chain verifies.
    let (s, audit) = call(&app, "GET", "/v1/audit?after=0", "", true).await;
    assert_eq!(s, StatusCode::OK);
    let recs = audit["records"].as_array().unwrap();
    let events: Vec<_> = recs.iter().map(|r| r["event"].as_str().unwrap()).collect();
    assert_eq!(events, ["job_accepted", "job_printed"]);
    assert_eq!(recs[1]["job"], id.as_str());
    assert_eq!(recs[1]["printer"], "DOCK-01");
    assert_eq!(
        recs[1]["content_sha256"],
        anoomark_agent::audit::sha256_hex(b"^XA^FO50,50^A0N,40,40^FDLP-0001^FS^XZ")
    );
    assert_eq!(recs[1]["prev"], recs[0]["hash"]);
    let (_, v) = call(&app, "GET", "/v1/audit/verify", "", true).await;
    assert_eq!(v["ok"], true, "{v}");
    assert_eq!(v["records"], 2);
    let (s, _) = call(&app, "GET", "/v1/audit", "", false).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn template_job_with_copies() {
    let dir = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let got = fake_printer(listener).await;
    let app = api::router(build(&config(dir.path(), addr), Some(SECRET.into())).unwrap());

    let data = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/templates/product-serial-4x2.data.json"
    ))
    .unwrap();
    let body = format!(
        r#"{{"printer":"DOCK-01","template":"product-serial-4x2","data":{data},"copies":2}}"#
    );
    let (s, resp) = call(&app, "POST", "/v1/jobs", &body, true).await;
    assert_eq!(s, StatusCode::ACCEPTED, "{resp}");
    wait_for(|| !got.lock().unwrap().is_empty()).await;
    let printed = got.lock().unwrap()[0].clone();
    assert_eq!(printed.matches("^XA").count(), 2);
    assert!(printed.contains("^FDSN-00012345^FS"));
}

#[tokio::test]
async fn bad_requests_are_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let app = api::router(
        build(
            &config(dir.path(), "127.0.0.1:1".into()),
            Some(SECRET.into()),
        )
        .unwrap(),
    );
    let cases = [
        (
            r#"{"printer":"NOPE","zpl":"^XA^XZ"}"#,
            StatusCode::NOT_FOUND,
        ),
        (
            r#"{"printer":"DOCK-01","template":"missing","variables":{}}"#,
            StatusCode::NOT_FOUND,
        ),
        (
            r#"{"printer":"$label.printer$","zpl":"^XA^XZ"}"#,
            StatusCode::BAD_REQUEST,
        ),
        (
            r#"{"printer":"DOCK-01","zpl":"not zpl"}"#,
            StatusCode::BAD_REQUEST,
        ),
        (
            r#"{"printer":"DOCK-01","template":"product-serial-4x2","variables":{}}"#,
            StatusCode::BAD_REQUEST,
        ),
    ];
    for (body, want) in cases {
        let (s, resp) = call(&app, "POST", "/v1/connectors/d365/print", body, true).await;
        assert_eq!(s, want, "{body} -> {resp}");
        assert!(resp["error"].is_string());
    }
}

#[tokio::test]
async fn retries_until_printer_comes_back_and_keeps_order() {
    let dir = tempfile::tempdir().unwrap();
    // Reserve a port, then close it so the printer is "offline".
    let addr = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap()
    };
    let app =
        api::router(build(&config(dir.path(), addr.to_string()), Some(SECRET.into())).unwrap());
    let mut ids = Vec::new();
    for n in 1..=3 {
        let body = format!(r#"{{"printer":"DOCK-01","zpl":"^XA^FD{n}^FS^XZ"}}"#);
        let (s, r) = call(&app, "POST", "/v1/jobs", &body, true).await;
        assert_eq!(s, StatusCode::ACCEPTED);
        ids.push(r["id"].as_str().unwrap().to_string());
    }
    // First job is retrying, printer shows offline.
    let app2 = app.clone();
    let first = ids[0].clone();
    for _ in 0..200 {
        let (_, j) = call(&app2, "GET", &format!("/v1/jobs/{first}"), "", true).await;
        if j["state"] == "retrying" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let (_, p) = call(&app, "GET", "/v1/printers", "", true).await;
    assert_eq!(p["printers"][0]["status"]["state"], "offline");
    assert_eq!(p["printers"][0]["status"]["queued"], 3);

    // Printer comes back.
    let got = fake_printer(TcpListener::bind(addr).await.unwrap()).await;
    for _ in 0..400 {
        if got.lock().unwrap().len() == 3 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    let got = got.lock().unwrap().clone();
    assert_eq!(got, vec!["^XA^FD1^FS^XZ", "^XA^FD2^FS^XZ", "^XA^FD3^FS^XZ"]);
    // Back online clears the error.
    let (_, p) = call(&app, "GET", "/v1/printers", "", true).await;
    assert_eq!(p["printers"][0]["status"]["state"], "online");
    assert!(p["printers"][0]["status"]["last_error"].is_null());
}

#[tokio::test]
async fn spooled_jobs_survive_restart() {
    let dir = tempfile::tempdir().unwrap();
    let dead = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().to_string()
    };
    // First run: printer offline, job is accepted and spooled.
    {
        let app = api::router(build(&config(dir.path(), dead), Some(SECRET.into())).unwrap());
        let (s, _) = call(
            &app,
            "POST",
            "/v1/jobs",
            r#"{"printer":"DOCK-01","zpl":"^XA^FDsurvivor^FS^XZ"}"#,
            true,
        )
        .await;
        assert_eq!(s, StatusCode::ACCEPTED);
    }
    // Second run ("after a restart") against a working printer.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let got = fake_printer(listener).await;
    let _state = build(&config(dir.path(), addr), Some(SECRET.into())).unwrap();
    wait_for(|| !got.lock().unwrap().is_empty()).await;
    assert_eq!(got.lock().unwrap()[0], "^XA^FDsurvivor^FS^XZ");
}

#[tokio::test]
async fn oversized_copies_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let app = api::router(
        build(
            &config(dir.path(), "127.0.0.1:1".into()),
            Some(SECRET.into()),
        )
        .unwrap(),
    );
    let zpl = format!("^XA^FD{}^FS^XZ", "x".repeat(100_000));
    let body = format!(r#"{{"printer":"DOCK-01","zpl":"{zpl}","copies":1000}}"#);
    let (s, _) = call(&app, "POST", "/v1/jobs", &body, true).await;
    assert_eq!(s, StatusCode::PAYLOAD_TOO_LARGE);
}

/// A fake Zebra printer: answers `~HS` with "paper out" until `fixed` is
/// set, then "ready", and records every label it receives.
async fn fake_zebra(
    listener: TcpListener,
    fixed: Arc<std::sync::atomic::AtomicBool>,
) -> Arc<Mutex<Vec<String>>> {
    use tokio::io::AsyncWriteExt;
    let got = Arc::new(Mutex::new(Vec::new()));
    let g = got.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut s, _)) = listener.accept().await else {
                break;
            };
            let mut buf = vec![0u8; 3];
            let n = s.read(&mut buf).await.unwrap_or(0);
            if &buf[..n] == b"~HS" {
                let paper_out = if fixed.load(std::sync::atomic::Ordering::SeqCst) {
                    0
                } else {
                    1
                };
                let reply = format!(
                    "\x02030,{paper_out},0,1245,000,0,0,0,000,0,0,0\x03\r\n\
                     \x02001,0,0,0,0,2,6,0,00000000,1,000\x03\r\n\x021234,0\x03\r\n"
                );
                let _ = s.write_all(reply.as_bytes()).await;
                continue;
            }
            buf.truncate(n);
            let _ = s.read_to_end(&mut buf).await;
            g.lock()
                .unwrap()
                .push(String::from_utf8_lossy(&buf).into_owned());
        }
    });
    got
}

#[tokio::test]
async fn jobs_wait_in_the_spool_while_the_printer_reports_paper_out() {
    let dir = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let fixed = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let got = fake_zebra(listener, fixed.clone()).await;
    let mut cfg = config(dir.path(), addr);
    cfg.printers[0].status_check = true;
    cfg.max_attempts = 1; // holds must not count as attempts
    let app = api::router(build(&cfg, Some(SECRET.into())).unwrap());

    let (s, r) = call(
        &app,
        "POST",
        "/v1/jobs",
        r#"{"printer":"DOCK-01","zpl":"^XA^FDhold^FS^XZ"}"#,
        true,
    )
    .await;
    assert_eq!(s, StatusCode::ACCEPTED);
    let id = r["id"].as_str().unwrap().to_string();
    let mut held = false;
    for _ in 0..200 {
        let (_, j) = call(&app, "GET", &format!("/v1/jobs/{id}"), "", true).await;
        if j["state"] == "retrying" {
            assert_eq!(j["attempts"], 0);
            held = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(held, "job was not held");
    let (_, p) = call(&app, "GET", "/v1/printers", "", true).await;
    assert_eq!(p["printers"][0]["status"]["state"], "error");
    assert_eq!(p["printers"][0]["status"]["problems"][0], "paper out");
    assert!(
        got.lock().unwrap().is_empty(),
        "nothing may reach a printer that is out of paper"
    );

    // Paper loaded: the held job prints, and only once.
    fixed.store(true, std::sync::atomic::Ordering::SeqCst);
    for _ in 0..400 {
        if !got.lock().unwrap().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert_eq!(*got.lock().unwrap(), vec!["^XA^FDhold^FS^XZ"]);
    let (_, j) = call(&app, "GET", &format!("/v1/jobs/{id}"), "", true).await;
    assert_eq!(j["state"], "done");
    let (_, p) = call(&app, "GET", "/v1/printers", "", true).await;
    assert_eq!(p["printers"][0]["status"]["state"], "online");
    assert!(p["printers"][0]["status"]["problems"].is_null());
}

#[tokio::test]
async fn printers_without_host_status_still_print() {
    let dir = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let got = fake_printer(listener).await; // never answers ~HS
    let mut cfg = config(dir.path(), addr);
    cfg.printers[0].status_check = true;
    let app = api::router(build(&cfg, Some(SECRET.into())).unwrap());
    let (s, _) = call(
        &app,
        "POST",
        "/v1/jobs",
        r#"{"printer":"DOCK-01","zpl":"^XA^FDx^FS^XZ"}"#,
        true,
    )
    .await;
    assert_eq!(s, StatusCode::ACCEPTED);
    for _ in 0..400 {
        if got.lock().unwrap().iter().any(|l| l.contains("^XA")) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    let got = got.lock().unwrap().clone();
    assert_eq!(got, vec!["~HS", "^XA^FDx^FS^XZ"]);
}

#[tokio::test]
async fn a_printer_that_goes_silent_is_held_not_printed_to() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use tokio::io::AsyncWriteExt;
    let dir = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    // A Zebra sends no ~HS reply while its head is open.
    let head_open = Arc::new(AtomicBool::new(false));
    let got = Arc::new(Mutex::new(Vec::<String>::new()));
    let (h, g) = (head_open.clone(), got.clone());
    tokio::spawn(async move {
        loop {
            let Ok((mut s, _)) = listener.accept().await else {
                break;
            };
            let mut buf = vec![0u8; 3];
            let n = s.read(&mut buf).await.unwrap_or(0);
            if &buf[..n] == b"~HS" {
                if !h.load(Ordering::SeqCst) {
                    let _ = s
                        .write_all(b"\x02030,0,0,1245,000,0,0,0,000,0,0,0\x03\r\n\x02001,0,0,0,0,2,6,0,00000000,1,000\x03\r\n\x021234,0\x03\r\n")
                        .await;
                }
                let mut rest = Vec::new();
                let _ = s.read_to_end(&mut rest).await;
                continue;
            }
            buf.truncate(n);
            let _ = s.read_to_end(&mut buf).await;
            g.lock()
                .unwrap()
                .push(String::from_utf8_lossy(&buf).into_owned());
        }
    });
    let mut cfg = config(dir.path(), addr);
    cfg.printers[0].status_check = true;
    let app = api::router(build(&cfg, Some(SECRET.into())).unwrap());
    let wait_for = |n: usize| {
        let got = got.clone();
        async move {
            for _ in 0..400 {
                if got.lock().unwrap().len() >= n {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
        }
    };
    call(
        &app,
        "POST",
        "/v1/jobs",
        r#"{"printer":"DOCK-01","zpl":"^XA^FD1^FS^XZ"}"#,
        true,
    )
    .await;
    wait_for(1).await;
    assert_eq!(got.lock().unwrap().len(), 1);

    head_open.store(true, Ordering::SeqCst);
    call(
        &app,
        "POST",
        "/v1/jobs",
        r#"{"printer":"DOCK-01","zpl":"^XA^FD2^FS^XZ"}"#,
        true,
    )
    .await;
    tokio::time::sleep(Duration::from_millis(2600)).await;
    assert_eq!(
        got.lock().unwrap().len(),
        1,
        "must not print while the printer is silent"
    );
    let (_, p) = call(&app, "GET", "/v1/printers", "", true).await;
    assert_eq!(p["printers"][0]["status"]["state"], "error");

    head_open.store(false, Ordering::SeqCst);
    wait_for(2).await;
    assert_eq!(*got.lock().unwrap(), vec!["^XA^FD1^FS^XZ", "^XA^FD2^FS^XZ"]);
}

/// A user with `roles` whose token is `token`.
fn user(name: &str, roles: &[&str], token: &str) -> anoomark_agent::users::UserConfig {
    serde_json::from_value(serde_json::json!({
        "name": name,
        "roles": roles,
        "token_sha256": anoomark_agent::audit::sha256_hex(token.as_bytes()),
    }))
    .unwrap()
}

async fn call_as(
    app: &axum::Router,
    token: &str,
    method: &str,
    uri: &str,
    body: &str,
) -> (StatusCode, serde_json::Value) {
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(method)
                .uri(uri)
                .header("content-type", "application/json")
                .header("authorization", format!("Bearer {token}"))
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = resp.status();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null),
    )
}

#[tokio::test]
async fn template_versions_need_a_second_person_to_approve() {
    let dir = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let got = fake_printer(listener).await;
    let mut cfg = config(dir.path(), addr);
    cfg.users = vec![
        user("priya", &["edit", "approve"], "t-priya"),
        user("sam", &["approve"], "t-sam"),
        user("line-3", &["print"], "t-line"),
        user("qa", &["audit"], "t-qa"),
    ];
    let app = api::router(build(&cfg, None).unwrap());
    let v1 = r#"{"name":"bin","width_mm":50,"height_mm":25,"fields":[{"name":"loc","required":true}],"elements":[{"type":"text","x_mm":2,"y_mm":2,"height_mm":4,"content":"BIN {{loc}}"}]}"#;
    let job = r#"{"printer":"DOCK-01","template":"bin","data":{"loc":"A-01"}}"#;

    // Roles are enforced.
    let (s, me) = call_as(&app, "t-line", "GET", "/v1/me", "").await;
    assert_eq!((s, me["name"].as_str()), (StatusCode::OK, Some("line-3")));
    let (s, _) = call_as(&app, "t-line", "POST", "/v1/templates/bin/versions", v1).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _) = call_as(&app, "t-line", "GET", "/v1/audit", "").await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _) = call_as(&app, "t-priya", "POST", "/v1/jobs", job).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "editors do not print");
    let (s, _) = call(&app, "GET", "/v1/templates", "", true).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED, "the shared secret is not set");

    // Priya drafts v1; nothing prints until someone else approves it.
    let (s, d) = call_as(
        &app,
        "t-priya",
        "POST",
        "/v1/templates/bin/versions?note=first",
        v1,
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{d}");
    assert_eq!(d["meta"]["version"], 1);
    assert_eq!(d["meta"]["state"], "draft");
    let (s, e) = call_as(&app, "t-line", "POST", "/v1/jobs", job).await;
    assert_eq!(s, StatusCode::CONFLICT, "{e}");
    let (s, e) = call_as(
        &app,
        "t-priya",
        "POST",
        "/v1/templates/bin/versions/1/approve",
        "",
    )
    .await;
    assert_eq!(s, StatusCode::FORBIDDEN, "{e}");
    assert!(e["error"].as_str().unwrap().contains("four-eyes"));
    let (s, a) = call_as(
        &app,
        "t-sam",
        "POST",
        "/v1/templates/bin/versions/1/approve",
        r#"{"note":"checked against spec"}"#,
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{a}");
    assert_eq!(a["meta"]["reviewer"], "sam");

    let (s, _) = call_as(&app, "t-line", "POST", "/v1/jobs", job).await;
    assert_eq!(s, StatusCode::ACCEPTED);
    wait_for(|| got.lock().unwrap().len() == 1).await;
    assert!(got.lock().unwrap()[0].contains("BIN A-01"));

    // v2 is a draft: v1 keeps printing. A draft may be withdrawn by its author.
    let v2 = v1.replace("BIN {{loc}}", "LOC {{loc}}");
    let (s, _) = call_as(&app, "t-priya", "POST", "/v1/templates/bin/versions", &v2).await;
    assert_eq!(s, StatusCode::CREATED);
    let (s, _) = call_as(&app, "t-line", "POST", "/v1/jobs", job).await;
    assert_eq!(s, StatusCode::ACCEPTED);
    wait_for(|| got.lock().unwrap().len() == 2).await;
    assert!(got.lock().unwrap()[1].contains("BIN A-01"));
    let (s, _) = call_as(
        &app,
        "t-line",
        "POST",
        "/v1/templates/bin/versions/2/reject",
        "",
    )
    .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, r) = call_as(
        &app,
        "t-priya",
        "POST",
        "/v1/templates/bin/versions/2/reject",
        r#"{"note":"typo"}"#,
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{r}");
    let (s, _) = call_as(
        &app,
        "t-sam",
        "POST",
        "/v1/templates/bin/versions/2/approve",
        "",
    )
    .await;
    assert_eq!(
        s,
        StatusCode::CONFLICT,
        "a rejected version cannot be approved"
    );

    // v3 approved by sam supersedes v1.
    let (s, _) = call_as(&app, "t-priya", "POST", "/v1/templates/bin/versions", &v2).await;
    assert_eq!(s, StatusCode::CREATED);
    let (s, a) = call_as(
        &app,
        "t-sam",
        "POST",
        "/v1/templates/bin/versions/3/approve",
        "",
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(a["superseded_version"], 1);
    let (_, list) = call_as(&app, "t-line", "GET", "/v1/templates/bin", "").await;
    let states: Vec<_> = list["versions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["state"].as_str().unwrap())
        .collect();
    assert_eq!(states, ["superseded", "rejected", "approved"]);
    let (s, v) = call_as(&app, "t-line", "GET", "/v1/templates/bin/versions/3", "").await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["template"]["elements"][0]["content"], "LOC {{loc}}");
    let (s, _) = call_as(&app, "t-line", "POST", "/v1/jobs", job).await;
    assert_eq!(s, StatusCode::ACCEPTED);
    wait_for(|| got.lock().unwrap().len() == 3).await;
    assert!(got.lock().unwrap()[2].contains("LOC A-01"));

    // Bad input.
    let (s, _) = call_as(&app, "t-priya", "POST", "/v1/templates/..%2Fx/versions", v1).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _) = call_as(
        &app,
        "t-priya",
        "POST",
        "/v1/templates/bin/versions",
        r#"{"name":"x"}"#,
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    // The audit trail tells the whole story, with names.
    wait_for(|| {
        anoomark_agent::audit::read_range(&dir.path().join("audit.jsonl"), 0, 100)
            .unwrap()
            .iter()
            .filter(|r| r.entry.event == "job_printed")
            .count()
            == 3
    })
    .await;
    let (s, a) = call_as(&app, "t-qa", "GET", "/v1/audit?limit=1000", "").await;
    assert_eq!(s, StatusCode::OK);
    let story: Vec<String> = a["records"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["event"] != "job_printed")
        .map(|r| {
            format!(
                "{} {} v{}",
                r["event"].as_str().unwrap(),
                r["actor"].as_str().unwrap(),
                r["version"].as_u64().map_or("-".into(), |v| v.to_string())
            )
        })
        .collect();
    assert_eq!(
        story,
        [
            "template_draft_created priya v1",
            "template_approved sam v1",
            "job_accepted line-3 v1",
            "template_draft_created priya v2",
            "job_accepted line-3 v1",
            "template_rejected priya v2",
            "template_draft_created priya v3",
            "template_approved sam v3",
            "job_accepted line-3 v3",
        ]
    );
    let (_, v) = call_as(&app, "t-qa", "GET", "/v1/audit/verify", "").await;
    assert_eq!(v["ok"], true);

    // Versions survive a restart.
    drop(app);
    let store =
        anoomark_agent::store::TemplateStore::open(dir.path().join("template-store")).unwrap();
    assert_eq!(store.approved("bin").unwrap().version, 3);
}

#[tokio::test]
async fn preview_renders_drafts_and_the_printing_version() {
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = config(dir.path(), "127.0.0.1:1".into());
    cfg.users = vec![
        user("priya", &["edit"], "t-priya"),
        user("line-3", &["print"], "t-line"),
    ];
    let app = api::router(build(&cfg, None).unwrap());

    // The page itself is public and locked down; the data needs a token.
    let res = app
        .clone()
        .oneshot(Request::get("/preview").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let csp = res.headers()["content-security-policy"].to_str().unwrap();
    assert!(csp.contains("script-src 'self'") && !csp.contains("unsafe-eval"));
    let html =
        String::from_utf8(res.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap();
    assert!(html.contains("/preview.js"));
    let res = app
        .clone()
        .oneshot(Request::get("/preview.js").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body = r#"{"template":"product-serial-4x2","data":{"product":"Widget","sku":"W-1","gtin":"09506000134352","serial":"S1"}}"#;
    let (s, _) = call(&app, "POST", "/v1/preview", body, false).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);

    // A fixed template, as it prints today.
    let (s, p) = call_as(&app, "t-line", "POST", "/v1/preview", body).await;
    assert_eq!(s, StatusCode::OK, "{p}");
    assert!(p["svg"].as_str().unwrap().starts_with("<svg"));
    assert!(p["zpl"].as_str().unwrap().contains("Widget"));
    assert_eq!(p["width_mm"], 101.6);
    assert_eq!(p["warnings"].as_array().unwrap().len(), 0, "{p}");

    // A draft can be previewed before anyone approves it.
    let v1 = r#"{"name":"bin","width_mm":50,"height_mm":25,"fields":[{"name":"loc","required":true}],"elements":[{"type":"text","x_mm":2,"y_mm":2,"height_mm":4,"content":"BIN {{loc}}"}]}"#;
    let (s, _) = call_as(&app, "t-priya", "POST", "/v1/templates/bin/versions", v1).await;
    assert_eq!(s, StatusCode::CREATED);
    let (s, p) = call_as(
        &app,
        "t-line",
        "POST",
        "/v1/preview",
        r#"{"template":"bin","version":1,"data":{"loc":"<A&1>"},"dpi":300}"#,
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{p}");
    let svg = p["svg"].as_str().unwrap();
    assert!(
        svg.contains("BIN &lt;A&amp;1&gt;"),
        "text is escaped in the SVG: {svg}"
    );
    let (s, e) = call_as(
        &app,
        "t-line",
        "POST",
        "/v1/preview",
        r#"{"template":"bin"}"#,
    )
    .await;
    assert_eq!(s, StatusCode::NOT_FOUND, "nothing approved yet: {e}");
    let (s, e) = call_as(
        &app,
        "t-line",
        "POST",
        "/v1/preview",
        r#"{"template":"bin","version":1}"#,
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "missing data: {e}");
    let (s, _) = call_as(
        &app,
        "t-line",
        "POST",
        "/v1/preview",
        r#"{"template":"bin","version":1,"data":{"loc":"x"},"dpi":7}"#,
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn open_mode_refuses_cross_site_and_rebound_requests() {
    let dir = tempfile::tempdir().unwrap();
    let app = api::router(build(&config(dir.path(), "127.0.0.1:1".into()), None).unwrap());
    let send = |host: &'static str, ctype: Option<&'static str>| {
        let app = app.clone();
        async move {
            let mut req = Request::builder()
                .method("POST")
                .uri("/v1/jobs")
                .header("host", host);
            if let Some(c) = ctype {
                req = req.header("content-type", c);
            }
            app.oneshot(
                req.body(Body::from(r#"{"printer":"DOCK-01","zpl":"^XA^XZ"}"#))
                    .unwrap(),
            )
            .await
            .unwrap()
            .status()
        }
    };
    assert_eq!(
        send("127.0.0.1:8080", Some("application/json")).await,
        StatusCode::ACCEPTED
    );
    assert_eq!(
        send("localhost", Some("application/json; charset=utf-8")).await,
        StatusCode::ACCEPTED
    );
    assert_eq!(
        send("[::1]:8080", Some("application/json")).await,
        StatusCode::ACCEPTED
    );
    assert_eq!(
        send("127.0.0.1:8080", Some("text/plain")).await,
        StatusCode::FORBIDDEN
    );
    assert_eq!(send("127.0.0.1:8080", None).await, StatusCode::FORBIDDEN);
    assert_eq!(
        send("evil.example:8080", Some("application/json")).await,
        StatusCode::FORBIDDEN
    );
}

#[tokio::test]
async fn resumed_jobs_are_audited() {
    let dir = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    // A job spooled by an older agent: no copies, no audit record.
    std::fs::create_dir_all(dir.path().join("spool")).unwrap();
    let id = "6f2c1a3e-9a4b-4b39-9d55-2f1d1b8c7e10";
    std::fs::write(
        dir.path().join("spool").join(format!("{id}.json")),
        format!(r#"{{"id":"{id}","printer":"DOCK-01","payload":"^XA^FDold^FS^XZ","source":"api","created_ms":1,"state":"queued","attempts":0}}"#),
    )
    .unwrap();
    let got = fake_printer(listener).await;
    let _state = build(&config(dir.path(), addr), Some(SECRET.into())).unwrap();
    wait_for(|| got.lock().unwrap().len() == 1).await;
    let audit = dir.path().join("audit.jsonl");
    wait_for(|| {
        anoomark_agent::audit::read_range(&audit, 0, 10)
            .unwrap()
            .len()
            == 2
    })
    .await;
    let recs = anoomark_agent::audit::read_range(&audit, 0, 10).unwrap();
    assert_eq!(recs[0].entry.event, "job_resumed");
    assert_eq!(recs[0].entry.job.unwrap().to_string(), id);
    assert_eq!(recs[0].entry.copies, None, "unknown, not 1");
    assert_eq!(recs[1].entry.event, "job_printed");
}

#[tokio::test]
async fn an_outage_longer_than_max_attempts_fails_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let addr = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap()
    };
    let mut cfg = config(dir.path(), addr.to_string());
    cfg.max_attempts = 1;
    cfg.give_up_after_mins = 60;
    let app = api::router(build(&cfg, Some(SECRET.into())).unwrap());
    let (s, r) = call(
        &app,
        "POST",
        "/v1/jobs",
        r#"{"printer":"DOCK-01","zpl":"^XA^FDafter-outage^FS^XZ"}"#,
        true,
    )
    .await;
    assert_eq!(s, StatusCode::ACCEPTED);
    let id = r["id"].as_str().unwrap().to_string();
    // Well past max_attempts while the printer is down.
    let mut attempts = 0;
    for _ in 0..200 {
        let (_, j) = call(&app, "GET", &format!("/v1/jobs/{id}"), "", true).await;
        assert_ne!(j["state"], "failed", "{j}");
        attempts = j["attempts"].as_u64().unwrap();
        if attempts >= 3 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(attempts >= 3);
    let got = fake_printer(TcpListener::bind(addr).await.unwrap()).await;
    wait_until("printed after the outage", 20, || {
        got.lock().unwrap().len() == 1
    })
    .await;
    assert_eq!(got.lock().unwrap()[0], "^XA^FDafter-outage^FS^XZ");
}

#[tokio::test]
async fn a_job_cut_off_while_sending_prints_again_and_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    std::fs::create_dir_all(dir.path().join("spool")).unwrap();
    let id = "7a1d2b3c-4e5f-4a6b-8c7d-9e0f1a2b3c4d";
    std::fs::write(
        dir.path().join("spool").join(format!("{id}.json")),
        format!(r#"{{"id":"{id}","printer":"DOCK-01","payload":"^XA^FDcut^FS^XZ","source":"api","created_ms":1,"state":"printing","attempts":1,"copies":1}}"#),
    )
    .unwrap();
    let got = fake_printer(listener).await;
    let _state = build(&config(dir.path(), addr), Some(SECRET.into())).unwrap();
    wait_for(|| got.lock().unwrap().len() == 1).await;
    let recs = anoomark_agent::audit::read_range(&dir.path().join("audit.jsonl"), 0, 10).unwrap();
    assert_eq!(recs[0].entry.event, "job_resumed");
    assert_eq!(
        recs[0].entry.detail.as_deref(),
        Some(anoomark_agent::queue::MAY_HAVE_PRINTED)
    );
}

#[tokio::test]
async fn an_unreadable_spool_file_is_set_aside_and_recorded() {
    let dir = tempfile::tempdir().unwrap();
    let spool = dir.path().join("spool");
    std::fs::create_dir_all(&spool).unwrap();
    std::fs::write(spool.join("broken.json"), b"{\"id\": tru").unwrap();
    let _state = build(
        &config(dir.path(), "127.0.0.1:1".into()),
        Some(SECRET.into()),
    )
    .unwrap();
    assert!(!spool.join("broken.json").exists());
    assert!(spool.join("unreadable").join("broken.json").exists());
    let recs = anoomark_agent::audit::read_range(&dir.path().join("audit.jsonl"), 0, 10).unwrap();
    assert_eq!(recs[0].entry.event, "spool_unreadable");
    assert!(recs[0]
        .entry
        .detail
        .as_deref()
        .unwrap()
        .contains("broken.json"));
}

/// A webhook receiver that records request bodies and answers 200.
async fn fake_webhook() -> (String, Arc<Mutex<Vec<String>>>) {
    use tokio::io::AsyncWriteExt;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/hook", listener.local_addr().unwrap());
    let got = Arc::new(Mutex::new(Vec::new()));
    let g = got.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut s, _)) = listener.accept().await else {
                break;
            };
            let mut buf = Vec::new();
            let mut chunk = [0u8; 4096];
            // Read headers, then Content-Length bytes of body.
            loop {
                let n = s.read(&mut chunk).await.unwrap_or(0);
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&chunk[..n]);
                let text = String::from_utf8_lossy(&buf).to_string();
                if let Some(i) = text.find("\r\n\r\n") {
                    let len = text[..i]
                        .lines()
                        .find_map(|l| {
                            l.to_ascii_lowercase()
                                .strip_prefix("content-length:")
                                .map(|v| v.trim().parse::<usize>().unwrap_or(0))
                        })
                        .unwrap_or(0);
                    if buf.len() >= i + 4 + len {
                        g.lock().unwrap().push(text[i + 4..i + 4 + len].to_string());
                        break;
                    }
                }
            }
            let _ = s
                .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 0\r\nconnection: close\r\n\r\n")
                .await;
        }
    });
    (url, got)
}

#[tokio::test]
async fn alerts_reach_the_webhook() {
    let dir = tempfile::tempdir().unwrap();
    let (url, hooks) = fake_webhook().await;
    // Nothing listens here: the printer is offline.
    let dead = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let dead_addr = dead.local_addr().unwrap().to_string();
    drop(dead);
    let mut cfg = config(dir.path(), dead_addr);
    cfg.site = "plant-7".into();
    cfg.max_attempts = 1;
    cfg.alert_grace_secs = 0;
    cfg.alerts = vec![serde_json::from_value(serde_json::json!({ "url": url })).unwrap()];
    let app = api::router(build(&cfg, Some(SECRET.into())).unwrap());
    let (s, _) = call(
        &app,
        "POST",
        "/v1/jobs",
        r#"{"printer":"DOCK-01","zpl":"^XA^FDx^FS^XZ"}"#,
        true,
    )
    .await;
    assert_eq!(s, StatusCode::ACCEPTED);
    for _ in 0..200 {
        if hooks.lock().unwrap().len() >= 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let got: Vec<serde_json::Value> = hooks
        .lock()
        .unwrap()
        .iter()
        .map(|b| serde_json::from_str(b).unwrap())
        .collect();
    let events: Vec<_> = got.iter().map(|v| v["event"].as_str().unwrap()).collect();
    assert!(events.contains(&"job_failed"), "{got:?}");
    assert!(events.contains(&"printer_offline"), "{got:?}");
    assert!(got
        .iter()
        .all(|v| v["site"] == "plant-7" && v["printer"] == "DOCK-01"));
}

#[tokio::test]
async fn fleet_view_shows_peers_and_unreachable_ones() {
    // Agent B, served over real HTTP.
    let dir_b = tempfile::tempdir().unwrap();
    let mut cfg_b = config(dir_b.path(), "127.0.0.1:1".into());
    cfg_b.site = "plant-9".into();
    cfg_b.printers[0].name = "LINE-2".into();
    let app_b = api::router(build(&cfg_b, Some("secret-b".into())).unwrap());
    let lb = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url_b = format!("http://{}", lb.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(lb, app_b).await.unwrap() });

    // A dead peer.
    let dead = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url_dead = format!("http://{}", dead.local_addr().unwrap());
    drop(dead);

    // Agent A lists both.
    let dir_a = tempfile::tempdir().unwrap();
    std::fs::write(dir_a.path().join("b.token"), "secret-b\n").unwrap();
    let mut cfg_a = config(dir_a.path(), "127.0.0.1:1".into());
    cfg_a.site = "plant-7".into();
    cfg_a.fleet = vec![
        serde_json::from_value(
            serde_json::json!({ "url": url_b, "token_file": dir_a.path().join("b.token") }),
        )
        .unwrap(),
        serde_json::from_value(serde_json::json!({ "url": url_dead })).unwrap(),
    ];
    let app_a = api::router(build(&cfg_a, Some(SECRET.into())).unwrap());

    let (s, f) = call(&app_a, "GET", "/v1/fleet", "", true).await;
    assert_eq!(s, StatusCode::OK, "{f}");
    let agents = f["agents"].as_array().unwrap();
    assert_eq!(agents.len(), 3);
    assert_eq!(agents[0]["site"], "plant-7");
    assert_eq!(agents[0]["printers"][0]["name"], "DOCK-01");
    assert_eq!(agents[1]["site"], "plant-9");
    assert_eq!(agents[1]["reachable"], true);
    assert_eq!(agents[1]["printers"][0]["name"], "LINE-2");
    assert_eq!(agents[2]["reachable"], false);
    assert!(agents[2]["error"].is_string());

    let (s, _) = call(&app_a, "GET", "/v1/fleet", "", false).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let res = app_a
        .clone()
        .oneshot(Request::get("/fleet").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert!(res.headers()["content-security-policy"]
        .to_str()
        .unwrap()
        .contains("script-src 'self'"));
}

/// A TCP proxy that can be cut, to make an agent look dead to its peer.
async fn cuttable_proxy(target: String) -> (String, Arc<std::sync::atomic::AtomicBool>) {
    use std::sync::atomic::{AtomicBool, Ordering};
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let up = Arc::new(AtomicBool::new(true));
    let u = up.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut inbound, _)) = listener.accept().await else {
                break;
            };
            if !u.load(Ordering::SeqCst) {
                drop(inbound);
                continue;
            }
            let target = target.clone();
            tokio::spawn(async move {
                if let Ok(mut out) = tokio::net::TcpStream::connect(target).await {
                    let _ = tokio::io::copy_bidirectional(&mut inbound, &mut out).await;
                }
            });
        }
    });
    (url, up)
}

async fn wait_until(what: &str, secs: u64, mut f: impl FnMut() -> bool) {
    for _ in 0..secs * 20 {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("timed out waiting for {what}");
}

async fn get_status(app: &axum::Router, uri: &str) -> StatusCode {
    app.clone()
        .oneshot(
            Request::get(uri)
                .header("host", "localhost")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap()
        .status()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn standby_takes_over_when_the_primary_goes_silent() {
    use std::sync::atomic::Ordering;
    // Standby S, served over HTTP, with a working printer.
    let dir_s = tempfile::tempdir().unwrap();
    let printer = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let printer_addr = printer.local_addr().unwrap().to_string();
    let printed = fake_printer(printer).await;
    let mut cfg_s = config(dir_s.path(), printer_addr);
    cfg_s.users = vec![user("primary", &["replicate"], "t-repl")];
    cfg_s.failover = Some(
        serde_json::from_value(serde_json::json!({
            "role": "standby", "heartbeat_secs": 1, "takeover_after_secs": 3, "takeover": "automatic",
            "replica_dir": dir_s.path().join("replica"),
        }))
        .unwrap(),
    );
    let state_s = build(&cfg_s, Some(SECRET.into())).unwrap();
    let app_s = api::router(state_s.clone());
    let ls = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr_s = ls.local_addr().unwrap().to_string();
    let serve_s = app_s.clone();
    tokio::spawn(async move { axum::serve(ls, serve_s).await.unwrap() });
    let (proxy, link) = cuttable_proxy(addr_s).await;

    // Primary P, whose printer is unreachable, so its job stays pending.
    let dir_p = tempfile::tempdir().unwrap();
    std::fs::write(dir_p.path().join("standby.token"), "t-repl").unwrap();
    let dead = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let dead_addr = dead.local_addr().unwrap().to_string();
    drop(dead);
    let mut cfg_p = config(dir_p.path(), dead_addr);
    cfg_p.failover = Some(
        serde_json::from_value(serde_json::json!({
            "role": "primary", "peer": proxy, "heartbeat_secs": 1,
            "peer_token_file": dir_p.path().join("standby.token"),
        }))
        .unwrap(),
    );
    let state_p = build(&cfg_p, Some(SECRET.into())).unwrap();
    let app_p = api::router(state_p.clone());

    // P becomes active once S answers; S stays passive.
    let p = state_p.failover.clone().unwrap();
    let s = state_s.failover.clone().unwrap();
    wait_until("primary active", 5, || {
        p.mode() == anoomark_agent::failover::Mode::Active
    })
    .await;
    assert_eq!(get_status(&app_p, "/healthz").await, StatusCode::OK);
    assert_eq!(
        get_status(&app_s, "/healthz").await,
        StatusCode::SERVICE_UNAVAILABLE
    );
    let (st, _) = call(
        &app_s,
        "POST",
        "/v1/jobs",
        r#"{"printer":"DOCK-01","zpl":"^XA^XZ"}"#,
        true,
    )
    .await;
    assert_eq!(
        st,
        StatusCode::SERVICE_UNAVAILABLE,
        "a passive standby takes no jobs"
    );

    // A job on P is copied to S at once.
    let (st, r) = call(
        &app_p,
        "POST",
        "/v1/jobs",
        r#"{"printer":"DOCK-01","zpl":"^XA^FDsaved by the standby^FS^XZ"}"#,
        true,
    )
    .await;
    assert_eq!(st, StatusCode::ACCEPTED);
    let id = r["id"].as_str().unwrap().to_string();
    assert!(dir_s
        .path()
        .join("replica")
        .join(format!("{id}.json"))
        .exists());

    // P "dies": S takes over after 3 s and prints the copy.
    link.store(false, Ordering::SeqCst);
    wait_until("standby prints the job", 10, || {
        printed
            .lock()
            .unwrap()
            .iter()
            .any(|l| l.contains("saved by the standby"))
    })
    .await;
    assert_eq!(s.mode(), anoomark_agent::failover::Mode::Active);
    assert_eq!(get_status(&app_s, "/healthz").await, StatusCode::OK);
    let audit_s =
        anoomark_agent::audit::read_range(&dir_s.path().join("audit.jsonl"), 0, 10).unwrap();
    let events: Vec<_> = audit_s.iter().map(|r| r.entry.event.as_str()).collect();
    assert_eq!(events[..2], ["job_replicated", "job_taken_over"]);

    // P comes back: it learns S took over, drops the job and steps aside.
    link.store(true, Ordering::SeqCst);
    wait_until("primary passive", 10, || {
        p.mode() == anoomark_agent::failover::Mode::Passive
    })
    .await;
    wait_until("job handed over", 5, || state_p.queue.pending().is_empty()).await;
    assert_eq!(
        get_status(&app_p, "/healthz").await,
        StatusCode::SERVICE_UNAVAILABLE
    );
    let (st, _) = call(
        &app_p,
        "POST",
        "/v1/jobs",
        r#"{"printer":"DOCK-01","zpl":"^XA^XZ"}"#,
        true,
    )
    .await;
    assert_eq!(st, StatusCode::SERVICE_UNAVAILABLE);
    let audit_p =
        anoomark_agent::audit::read_range(&dir_p.path().join("audit.jsonl"), 0, 10).unwrap();
    assert!(audit_p.iter().any(|r| r.entry.event == "job_handed_over"));
    assert_eq!(
        printed.lock().unwrap().len(),
        1,
        "printed once, by the standby"
    );

    // An administrator hands printing back to P.
    let (st, _) = call_as(&app_s, "t-repl", "POST", "/v1/failover/release", "").await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    let (st, r) = call(&app_s, "POST", "/v1/failover/release", "", true).await;
    assert_eq!(st, StatusCode::OK, "{r}");
    wait_until("primary active again", 10, || {
        p.mode() == anoomark_agent::failover::Mode::Active
    })
    .await;
    assert_eq!(s.mode(), anoomark_agent::failover::Mode::Passive);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_standby_never_takes_over_a_primary_it_has_not_heard_and_remembers_a_takeover() {
    let dir = tempfile::tempdir().unwrap();
    let printer = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let printer_addr = printer.local_addr().unwrap().to_string();
    let printed = fake_printer(printer).await;
    let standby_cfg = |dir: &std::path::Path, addr: String| {
        let mut c = config(dir, addr);
        c.users = vec![user("primary", &["replicate"], "t-repl")];
        c.failover = Some(
            serde_json::from_value(serde_json::json!({
                "role": "standby", "heartbeat_secs": 1, "takeover_after_secs": 3, "takeover": "automatic",
                "replica_dir": dir.join("replica"),
            }))
            .unwrap(),
        );
        c
    };
    let state = build(
        &standby_cfg(dir.path(), printer_addr.clone()),
        Some(SECRET.into()),
    )
    .unwrap();
    let app = api::router(state.clone());
    let f = state.failover.clone().unwrap();

    // A copy arrives, but no heartbeat ever: no takeover.
    let job = r#"{"id":"0b5c8a5e-6f4e-4a0e-9f3a-1c2d3e4f5a6b","printer":"DOCK-01","payload":"^XA^FDcopy^FS^XZ","source":"api","created_ms":1,"state":"queued","attempts":0,"copies":1}"#;
    let (s, r) = call_as(&app, "t-repl", "POST", "/v1/replica/jobs", job).await;
    assert_eq!(s, StatusCode::OK, "{r}");
    let unknown = job.replace("DOCK-01", "NOPE");
    let (s, _) = call_as(&app, "t-repl", "POST", "/v1/replica/jobs", &unknown).await;
    assert_eq!(
        s,
        StatusCode::BAD_REQUEST,
        "copies for unknown printers are refused"
    );
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert_eq!(f.mode(), anoomark_agent::failover::Mode::Passive);
    assert!(printed.lock().unwrap().is_empty());

    // One heartbeat, then silence: it takes over and prints the copy.
    let (s, _) = call_as(
        &app,
        "t-repl",
        "POST",
        "/v1/replica/heartbeat",
        r#"{"done":[]}"#,
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    wait_until("takeover", 10, || {
        f.mode() == anoomark_agent::failover::Mode::Active
    })
    .await;
    wait_until("copy printed", 5, || printed.lock().unwrap().len() == 1).await;
    // While active it takes no copies.
    let (s, _) = call_as(&app, "t-repl", "POST", "/v1/replica/jobs", job).await;
    assert_eq!(s, StatusCode::CONFLICT);

    // Restarted, it is still the active one and still reports the job as taken.
    drop(app);
    let state2 = build(&standby_cfg(dir.path(), printer_addr), Some(SECRET.into())).unwrap();
    let f2 = state2.failover.clone().unwrap();
    assert_eq!(f2.mode(), anoomark_agent::failover::Mode::Active);
    let reply = f2.heartbeat(&Default::default());
    assert_eq!(reply.mode, "active");
    assert_eq!(reply.taken_over.len(), 1);
    // Released, it stands by again and forgets the takeover.
    f2.release(&state2.queue, true).unwrap();
    assert_eq!(f2.heartbeat(&Default::default()).mode, "standby");
    assert!(!dir.path().join("replica").join("active.state").exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn by_default_a_standby_waits_for_an_administrator_to_take_over() {
    let dir = tempfile::tempdir().unwrap();
    let printer = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let printer_addr = printer.local_addr().unwrap().to_string();
    let printed = fake_printer(printer).await;
    let mut cfg = config(dir.path(), printer_addr);
    cfg.users = vec![user("primary", &["replicate"], "t-repl")];
    cfg.failover = Some(
        serde_json::from_value(serde_json::json!({
            "role": "standby", "heartbeat_secs": 1, "takeover_after_secs": 3,
            "replica_dir": dir.path().join("replica"),
        }))
        .unwrap(),
    );
    let state = build(&cfg, Some(SECRET.into())).unwrap();
    let app = api::router(state.clone());
    let f = state.failover.clone().unwrap();

    let job = r#"{"id":"3b5c8a5e-6f4e-4a0e-9f3a-1c2d3e4f5a6b","printer":"DOCK-01","payload":"^XA^FDcopy^FS^XZ","source":"api","created_ms":1,"state":"queued","attempts":0,"copies":1}"#;
    let (s, r) = call_as(&app, "t-repl", "POST", "/v1/replica/jobs", job).await;
    assert_eq!(s, StatusCode::OK, "{r}");
    let (s, _) = call_as(
        &app,
        "t-repl",
        "POST",
        "/v1/replica/heartbeat",
        r#"{"done":[]}"#,
    )
    .await;
    assert_eq!(s, StatusCode::OK);

    // The primary is still heard: taking over is refused without force.
    let (s, r) = call(&app, "POST", "/v1/failover/takeover", "", true).await;
    assert_eq!(s, StatusCode::CONFLICT, "{r}");
    assert!(r["error"].as_str().unwrap().contains("heartbeat"), "{r}");

    // Silent past the limit: reported, but no takeover by itself.
    wait_until("primary reported silent", 10, || {
        f.status()["primary_silent"] == serde_json::json!(true)
    })
    .await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(f.mode(), anoomark_agent::failover::Mode::Passive);
    assert!(printed.lock().unwrap().is_empty());
    assert_eq!(f.status()["takeover"], "manual");

    // Only an administrator takes over.
    let (s, _) = call_as(&app, "t-repl", "POST", "/v1/failover/takeover", "").await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, r) = call(&app, "POST", "/v1/failover/takeover", "", true).await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(f.mode(), anoomark_agent::failover::Mode::Active);
    wait_until("copy printed", 5, || printed.lock().unwrap().len() == 1).await;
    let (s, _) = call(&app, "POST", "/v1/failover/takeover", "", true).await;
    assert_eq!(s, StatusCode::CONFLICT, "already active");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_restarted_primary_does_not_reprint_what_its_standby_printed() {
    // A standby that has taken over job A (but not B).
    let a = "11111111-1111-4111-8111-111111111111";
    let b = "22222222-2222-4222-8222-222222222222";
    let fake_standby = axum::Router::new()
        .route(
            "/v1/replica/heartbeat",
            axum::routing::post(move || async move {
                axum::Json(serde_json::json!({ "mode": "active", "taken_over": [a] }))
            }),
        )
        .route("/v1/replica/jobs", axum::routing::post(|| async { "ok" }));
    let ls = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", ls.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(ls, fake_standby).await.unwrap() });

    // The primary restarts with A and B still in its spool.
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("spool")).unwrap();
    for (id, text) in [(a, "A"), (b, "B")] {
        std::fs::write(
            dir.path().join("spool").join(format!("{id}.json")),
            format!(r#"{{"id":"{id}","printer":"DOCK-01","payload":"^XA^FD{text}^FS^XZ","source":"api","created_ms":1,"state":"queued","attempts":0,"copies":1}}"#),
        )
        .unwrap();
    }
    std::fs::write(dir.path().join("t"), "x").unwrap();
    let printer = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = printer.local_addr().unwrap().to_string();
    let printed = fake_printer(printer).await;
    let mut cfg = config(dir.path(), addr);
    cfg.failover = Some(
        serde_json::from_value(serde_json::json!({
            "role": "primary", "peer": url, "heartbeat_secs": 1, "peer_token_file": dir.path().join("t"),
        }))
        .unwrap(),
    );
    let state = build(&cfg, Some(SECRET.into())).unwrap();
    wait_until("B printed", 10, || printed.lock().unwrap().len() == 1).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    let got = printed.lock().unwrap().clone();
    assert_eq!(got, vec!["^XA^FDB^FS^XZ"], "A was printed by the standby");
    assert_eq!(
        state.failover.as_ref().unwrap().mode(),
        anoomark_agent::failover::Mode::Passive
    );
    let audit = anoomark_agent::audit::read_range(&dir.path().join("audit.jsonl"), 0, 10).unwrap();
    assert!(audit
        .iter()
        .any(|r| r.entry.event == "job_handed_over" && r.entry.job.unwrap().to_string() == a));
    assert!(!dir.path().join("spool").join(format!("{a}.json")).exists());
}

#[tokio::test]
async fn approval_runs_the_label_check() {
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = config(dir.path(), "127.0.0.1:1".into());
    cfg.users = vec![
        user("priya", &["edit"], "t-priya"),
        user("sam", &["approve"], "t-sam"),
        user("qa", &["audit"], "t-qa"),
    ];
    let app = api::router(build(&cfg, None).unwrap());
    // The barcode starts 35 mm into a 50 mm label and runs off the edge.
    let bad = r#"{"name":"bin","width_mm":50,"height_mm":25,"fields":[{"name":"sku","required":true}],"elements":[{"type":"barcode","x_mm":35,"y_mm":3,"symbology":"code128","height_mm":10,"module_dots":2,"content":"{{sku}}"}]}"#;
    let good = bad.replace(r#""x_mm":35"#, r#""x_mm":5"#);
    for t in [bad, good.as_str()] {
        let (s, _) = call_as(&app, "t-priya", "POST", "/v1/templates/bin/versions", t).await;
        assert_eq!(s, StatusCode::CREATED);
    }

    // The review page sees the same report before anyone approves.
    let (s, p) = call_as(
        &app,
        "t-sam",
        "POST",
        "/v1/preview",
        r#"{"template":"bin","version":1,"data":{"sku":"BIN-0001"}}"#,
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{p}");
    assert!(p["check"]["findings"]
        .as_array()
        .unwrap()
        .iter()
        .any(|f| f["code"] == "off_label" && f["severity"] == "error"));

    // Errors block the approval and come back with the report.
    let (s, e) = call_as(
        &app,
        "t-sam",
        "POST",
        "/v1/templates/bin/versions/1/approve",
        r#"{"data":{"sku":"BIN-0001"}}"#,
    )
    .await;
    assert_eq!(s, StatusCode::CONFLICT, "{e}");
    assert!(e["error"].as_str().unwrap().contains("label check"), "{e}");
    assert!(!e["check"]["findings"].as_array().unwrap().is_empty());
    // Overriding needs a reason.
    let (s, e) = call_as(
        &app,
        "t-sam",
        "POST",
        "/v1/templates/bin/versions/1/approve",
        r#"{"override_check":true}"#,
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{e}");
    let (s, a) = call_as(
        &app,
        "t-sam",
        "POST",
        "/v1/templates/bin/versions/1/approve",
        r#"{"override_check":true,"note":"wide stock on line 2"}"#,
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{a}");
    assert_eq!(a["meta"]["review_note"], "wide stock on line 2");

    // A clean draft passes; with no data the check uses sample values.
    let (s, a) = call_as(
        &app,
        "t-sam",
        "POST",
        "/v1/templates/bin/versions/2/approve",
        "",
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{a}");
    assert_eq!(a["check"]["findings"].as_array().unwrap().len(), 0, "{a}");
    assert_eq!(a["check"]["symbols_read"], 1);

    // The audit log records what the check said.
    let (_, log) = call_as(&app, "t-qa", "GET", "/v1/audit?limit=100", "").await;
    let details: Vec<&str> = log["records"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["event"] == "template_approved")
        .map(|r| r["detail"].as_str().unwrap())
        .collect();
    assert_eq!(details.len(), 2);
    assert!(
        details[0].starts_with("wide stock on line 2 [check found")
            && details[0].contains("off_label"),
        "{details:?}"
    );
    assert_eq!(details[1], "check passed at 203 dpi");
}

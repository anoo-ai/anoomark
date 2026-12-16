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
        printers: vec![PrinterConfig {
            name: "DOCK-01".into(),
            address,
            dpi: 203,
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

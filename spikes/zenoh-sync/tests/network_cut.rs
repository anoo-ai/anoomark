// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2026 ANOO Intelligence, LLC

//! Two sites, a link between them that we cut and restore.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::net::{TcpListener, TcpStream};
use zenoh_sync_spike::{Endpoints, Site};

/// A TCP relay to `target` that can be cut (every connection dropped, new
/// ones refused) and restored, like a WAN link going down.
async fn link(target: String) -> (String, Arc<AtomicBool>) {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap().to_string();
    let up = Arc::new(AtomicBool::new(true));
    let live: Arc<Mutex<Vec<tokio::task::JoinHandle<()>>>> = Arc::default();
    let (u, lv) = (up.clone(), live.clone());
    // Drop every open connection the moment the link goes down.
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_millis(20)).await;
            if !u.load(Ordering::SeqCst) {
                for h in lv.lock().unwrap().drain(..) {
                    h.abort();
                }
            }
        }
    });
    let u = up.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut a, _)) = l.accept().await else {
                break;
            };
            if !u.load(Ordering::SeqCst) {
                continue; // dropped: connection refused in effect
            }
            let t = target.clone();
            let h = tokio::spawn(async move {
                if let Ok(mut b) = TcpStream::connect(t).await {
                    let _ = tokio::io::copy_bidirectional(&mut a, &mut b).await;
                }
            });
            live.lock().unwrap().push(h);
        }
    });
    (addr, up)
}

fn port() -> String {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    l.local_addr().unwrap().to_string()
}

async fn until(what: &str, secs: u64, f: impl Fn() -> bool) {
    for _ in 0..secs * 20 {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("timed out: {what}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn records_written_during_a_cut_reach_the_other_site_after_it() {
    let depot = port();
    let (relay, up) = link(depot.clone()).await;
    let b = Site::open(
        "depot",
        Endpoints {
            listen: vec![format!("tcp/{depot}")],
            connect: vec![],
        },
        vec![],
    )
    .await
    .unwrap();
    let a = Site::open(
        "plant",
        Endpoints {
            listen: vec![format!("tcp/{}", port())],
            connect: vec![format!("tcp/{relay}")],
        },
        vec![],
    )
    .await
    .unwrap();

    a.record("job_printed").await.unwrap();
    a.record("job_printed").await.unwrap();
    b.record("job_accepted").await.unwrap();
    until("both sites hold 3 records", 20, || {
        a.records().len() == 3 && b.records().len() == 3
    })
    .await;

    // The link goes down. Both sites keep working on their own.
    up.store(false, Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(500)).await;
    for _ in 0..3 {
        a.record("job_printed").await.unwrap();
    }
    for _ in 0..2 {
        b.record("job_printed").await.unwrap();
    }
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(
        a.records().len(),
        6,
        "plant must not see the depot's records while cut"
    );
    assert_eq!(
        b.records().len(),
        5,
        "depot must not see the plant's records while cut"
    );

    // The link comes back: they agree without anyone doing anything.
    up.store(true, Ordering::SeqCst);
    until("both sites hold all 8 records", 30, || {
        a.records().len() == 8 && b.records().len() == 8
    })
    .await;
    assert_eq!(a.records(), b.records());
    a.close().await.unwrap();
    b.close().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_site_that_was_off_catches_up_when_it_comes_back() {
    let plant = port();
    let a = Site::open(
        "plant",
        Endpoints {
            listen: vec![format!("tcp/{plant}")],
            connect: vec![],
        },
        vec![],
    )
    .await
    .unwrap();
    let ep = || Endpoints {
        listen: vec![format!("tcp/{}", port())],
        connect: vec![format!("tcp/{plant}")],
    };
    let b = Site::open("depot", ep(), vec![]).await.unwrap();
    b.record("job_printed").await.unwrap();
    until("plant holds the depot's record", 20, || {
        a.records().len() == 1
    })
    .await;

    // The depot shuts down (power cut); the plant goes on printing.
    let kept = b.records();
    b.close().await.unwrap();
    for _ in 0..4 {
        a.record("job_printed").await.unwrap();
    }
    // Back on, with what it had on disk: it numbers on from there and
    // catches up.
    let b = Site::open("depot", ep(), kept).await.unwrap();
    assert_eq!(b.record("job_printed").await.unwrap().seq, 2);
    until("both hold all 6 records", 30, || {
        a.records().len() == 6 && b.records().len() == 6
    })
    .await;
    assert_eq!(a.records(), b.records());
    a.close().await.unwrap();
    b.close().await.unwrap();
}

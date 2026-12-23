// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2026 ANOO Intelligence, LLC

//! Run one site by hand: `cargo run --example site -- plant tcp/0.0.0.0:7447 [tcp/peer:7447]`
//! Each line typed on stdin is recorded; every 2 s the site prints how many
//! records it holds.

use std::time::Duration;
use zenoh_sync_spike::{Endpoints, Site};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (name, listen) = (
        a.first().cloned().unwrap_or("plant".into()),
        a.get(1).cloned(),
    );
    let site = Site::open(
        &name,
        Endpoints {
            listen: listen.into_iter().collect(),
            connect: a.iter().skip(2).cloned().collect(),
        },
        vec![],
    )
    .await?;
    let site = std::sync::Arc::new(site);
    let s = site.clone();
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(2)).await;
            println!("{} records", s.records().len());
        }
    });
    let mut line = String::new();
    while std::io::stdin().read_line(&mut line)? > 0 {
        site.record(line.trim()).await?;
        line.clear();
    }
    Ok(())
}

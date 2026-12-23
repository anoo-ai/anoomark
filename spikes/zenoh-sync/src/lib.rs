// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2026 ANOO Intelligence, LLC

//! Feasibility spike: AnooMark sites that keep each other's audit records
//! (what printed where, when) through a network cut, peer to peer over
//! Eclipse Zenoh, with no broker and no cloud.
//!
//! Each site keeps every record it knows. A new record is published at
//! once; when the network is cut it stays local, and a background loop
//! asks the peers for what it is missing (anti-entropy) until they agree.
//! Records never change once written, so merging is a set union and needs
//! no clocks or conflict rules.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::anyhow;
use serde::{Deserialize, Serialize};

/// One audit record (a stand-in for the agent's hash-chained entries).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    /// Site that wrote it.
    pub site: String,
    /// Number within that site, from 1.
    pub seq: u64,
    /// What happened, e.g. "job_printed".
    pub event: String,
}

impl Record {
    fn key(&self) -> String {
        format!("anoomark/audit/{}/{}", self.site, self.seq)
    }
}

type Store = Arc<Mutex<BTreeMap<(String, u64), Record>>>;

/// A site taking part in the sync.
pub struct Site {
    name: String,
    session: zenoh::Session,
    store: Store,
    next: Mutex<u64>,
    stop: tokio::sync::watch::Sender<bool>,
}

/// How a site joins the network: where it listens and which peers it dials.
pub struct Endpoints {
    /// e.g. `tcp/127.0.0.1:7447`
    pub listen: Vec<String>,
    /// e.g. `tcp/10.0.0.2:7447`
    pub connect: Vec<String>,
}

impl Site {
    /// Join as `name`, keeping `known` records (from disk, after a
    /// restart). Peers are dialled again and again while unreachable.
    pub async fn open(name: &str, ep: Endpoints, known: Vec<Record>) -> anyhow::Result<Self> {
        let mut c = zenoh::Config::default();
        let set = |c: &mut zenoh::Config, k: &str, v: String| {
            c.insert_json5(k, &v).map_err(|e| anyhow!("{k}: {e}"))
        };
        set(&mut c, "mode", r#""peer""#.into())?;
        set(&mut c, "scouting/multicast/enabled", "false".into())?;
        set(
            &mut c,
            "listen/endpoints",
            serde_json::to_string(&ep.listen)?,
        )?;
        set(
            &mut c,
            "connect/endpoints",
            serde_json::to_string(&ep.connect)?,
        )?;
        // Keep dialling a peer that is down, quickly, for ever.
        set(&mut c, "connect/timeout_ms", "-1".into())?;
        set(&mut c, "connect/exit_on_failure", "false".into())?;
        set(
            &mut c,
            "connect/retry",
            r#"{"period_init_ms": 200, "period_max_ms": 1000, "period_increase_factor": 2}"#.into(),
        )?;
        let session = zenoh::open(c).await.map_err(|e| anyhow!(e))?;

        let store: Store = Arc::new(Mutex::new(
            known
                .into_iter()
                .map(|r| ((r.site.clone(), r.seq), r))
                .collect(),
        ));
        let next = store
            .lock()
            .unwrap()
            .keys()
            .filter(|(s, _)| s == name)
            .map(|(_, n)| n + 1)
            .max()
            .unwrap_or(1);

        // Live records from peers.
        let st = store.clone();
        session
            .declare_subscriber("anoomark/audit/**")
            .callback(move |s| {
                if let Ok(r) = serde_json::from_slice::<Record>(&s.payload().to_bytes()) {
                    st.lock().unwrap().insert((r.site.clone(), r.seq), r);
                }
            })
            .background()
            .await
            .map_err(|e| anyhow!(e))?;

        // Answer a peer's catch-up query with every record held.
        let st = store.clone();
        session
            .declare_queryable(format!("anoomark/sync/{name}"))
            .callback(move |q| {
                let all: Vec<Record> = st.lock().unwrap().values().cloned().collect();
                let body = serde_json::to_vec(&all).unwrap_or_default();
                let _ = zenoh::Wait::wait(q.reply(q.key_expr().clone(), body));
            })
            .background()
            .await
            .map_err(|e| anyhow!(e))?;

        let (stop, mut stopped) = tokio::sync::watch::channel(false);
        // Anti-entropy: ask the peers for everything, merge what is new.
        let (sess, st, me) = (session.clone(), store.clone(), name.to_string());
        tokio::spawn(async move {
            loop {
                if let Ok(replies) = sess
                    .get("anoomark/sync/*")
                    .timeout(Duration::from_millis(800))
                    .await
                {
                    while let Ok(reply) = replies.recv_async().await {
                        let Ok(s) = reply.result() else { continue };
                        if s.key_expr().as_str() == format!("anoomark/sync/{me}") {
                            continue;
                        }
                        if let Ok(rs) =
                            serde_json::from_slice::<Vec<Record>>(&s.payload().to_bytes())
                        {
                            let mut m = st.lock().unwrap();
                            for r in rs {
                                m.entry((r.site.clone(), r.seq)).or_insert(r);
                            }
                        }
                    }
                }
                tokio::select! {
                    _ = tokio::time::sleep(Duration::from_millis(300)) => {}
                    _ = stopped.changed() => break,
                }
            }
        });

        Ok(Self {
            name: name.into(),
            session,
            store,
            next: Mutex::new(next),
            stop,
        })
    }

    /// Write a record here and offer it to the peers (lost if they are cut
    /// off; the catch-up loop delivers it later).
    pub async fn record(&self, event: &str) -> anyhow::Result<Record> {
        let seq = {
            let mut n = self.next.lock().unwrap();
            let s = *n;
            *n += 1;
            s
        };
        let r = Record {
            site: self.name.clone(),
            seq,
            event: event.into(),
        };
        self.store
            .lock()
            .unwrap()
            .insert((r.site.clone(), r.seq), r.clone());
        let _ = self.session.put(r.key(), serde_json::to_vec(&r)?).await;
        Ok(r)
    }

    /// Every record this site holds, in order.
    pub fn records(&self) -> Vec<Record> {
        self.store.lock().unwrap().values().cloned().collect()
    }

    /// Leave the network (records are kept by the caller).
    pub async fn close(self) -> anyhow::Result<()> {
        let _ = self.stop.send(true);
        self.session.close().await.map_err(|e| anyhow!(e))
    }
}

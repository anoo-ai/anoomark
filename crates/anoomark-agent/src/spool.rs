// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2026 ANOO Intelligence, LLC

//! Store-and-forward: every accepted job is written to disk before the API
//! answers, and removed only after the printer has taken it. A crash or
//! power cut loses nothing; the agent resumes the queue on restart.

use std::path::{Path, PathBuf};

use crate::job::Job;

/// A directory of pending jobs, one JSON file each.
#[derive(Debug, Clone)]
pub struct Spool {
    dir: PathBuf,
}

impl Spool {
    /// Open (and create) the spool directory.
    pub fn open(dir: &Path) -> std::io::Result<Self> {
        std::fs::create_dir_all(dir.join("failed"))?;
        Ok(Self {
            dir: dir.to_path_buf(),
        })
    }

    fn path(&self, job: &Job) -> PathBuf {
        self.dir.join(format!("{}.json", job.id))
    }

    /// Persist a job atomically (write to a temp file, then rename).
    pub fn save(&self, job: &Job) -> std::io::Result<()> {
        crate::fsutil::write_atomic(&self.path(job), &serde_json::to_vec(job)?)
    }

    /// Forget a job that has printed.
    pub fn remove(&self, job: &Job) -> std::io::Result<()> {
        match std::fs::remove_file(self.path(job)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }

    /// Forget a job by id.
    pub fn remove_id(&self, id: uuid::Uuid) -> std::io::Result<()> {
        match std::fs::remove_file(self.dir.join(format!("{id}.json"))) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }

    /// Move a job that gave up into `failed/` for inspection.
    pub fn fail(&self, job: &Job) -> std::io::Result<()> {
        std::fs::write(
            self.dir.join("failed").join(format!("{}.json", job.id)),
            serde_json::to_vec(job)?,
        )?;
        self.remove(job)
    }

    /// Load pending jobs, oldest first.
    pub fn load(&self) -> std::io::Result<Vec<Job>> {
        let mut jobs = Vec::new();
        for entry in std::fs::read_dir(&self.dir)? {
            let p = entry?.path();
            if p.extension().is_some_and(|e| e == "json") {
                match std::fs::read(&p).map(|b| serde_json::from_slice::<Job>(&b)) {
                    Ok(Ok(job)) => jobs.push(job),
                    _ => tracing::warn!(path = %p.display(), "skipping unreadable spool file"),
                }
            }
        }
        jobs.sort_by_key(|j| (j.created_ms, j.id));
        Ok(jobs)
    }
}

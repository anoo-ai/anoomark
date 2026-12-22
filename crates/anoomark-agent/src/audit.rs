// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2026 ANOO Intelligence, LLC

//! Tamper-evident, append-only JSON Lines audit log.
//!
//! Each record carries the SHA-256 of the previous one, so editing,
//! inserting or deleting a line breaks the chain. See `docs/audit.md`.
//!
//! First draft by Gemini 4 Neon (agy); reviewed and hardened by the
//! maintainer (see `docs/ai-provenance.md`).

use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Previous-hash sentinel used by the first record in an audit log (64 `'0'` characters).
pub const GENESIS: &str = "0000000000000000000000000000000000000000000000000000000000000000";

/// Caller-supplied payload for a single audit event.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Entry {
    /// Event identifier (for example `"job_accepted"`, `"job_printed"`, `"template_approved"`).
    pub event: String,
    /// Optional actor or principal responsible for the event.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor: Option<String>,
    /// Optional print job UUID associated with the event.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub job: Option<uuid::Uuid>,
    /// Optional target printer identifier.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub printer: Option<String>,
    /// Optional label template identifier.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template: Option<String>,
    /// Optional template version number.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<u32>,
    /// Optional SHA-256 hex digest of the printed content.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_sha256: Option<String>,
    /// Optional number of label copies requested or printed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copies: Option<u32>,
    /// Optional free-form event detail.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// A chained, hash-linked audit record persisted as one JSON Line.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Record {
    /// Consecutive 1-based sequence number.
    pub seq: u64,
    /// Event timestamp in milliseconds since the Unix epoch.
    pub time_ms: u64,
    /// Flattened caller-supplied event payload.
    #[serde(flatten)]
    pub entry: Entry,
    /// Lowercase hex SHA-256 of the previous record, or [`GENESIS`] for the first record.
    pub prev: String,
    /// Lowercase hex SHA-256 of this record serialized with `hash` set to `""`.
    pub hash: String,
}

/// Errors returned by audit log operations.
#[derive(Debug, thiserror::Error)]
pub enum AuditError {
    /// An underlying filesystem or I/O error.
    #[error("audit log i/o: {0}")]
    Io(#[from] std::io::Error),
    /// An earlier write failed and could not be taken back, so the agent
    /// stops writing rather than build on a damaged chain.
    #[error("audit log is out of service after a failed write: {0}")]
    Broken(String),
    /// A corrupted, truncated, or tampered audit log entry.
    #[error("audit log line {line}: {reason}")]
    Corrupt {
        /// 1-based line number where corruption was detected.
        line: u64,
        /// Human-readable reason describing the integrity failure.
        reason: String,
    },
}

/// Summary returned by [`verify`] after validating an audit log file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifyReport {
    /// Total number of valid records verified.
    pub records: u64,
    /// Hash of the last verified record, or [`GENESIS`] when the log is empty.
    pub last_hash: String,
}

#[derive(Debug)]
struct State {
    file: File,
    /// Length of the file after the last complete record.
    len: u64,
    /// Set when a failed write could not be rolled back.
    broken: Option<String>,
    seq: u64,
    last_hash: String,
}

/// A tamper-evident, append-only JSON Lines audit log backed by a single file.
#[derive(Debug)]
pub struct AuditLog {
    path: PathBuf,
    state: Mutex<State>,
}

/// Lowercase hex SHA-256 of `bytes`.
pub fn sha256_hex(bytes: &[u8]) -> String {
    to_hex(Sha256::digest(bytes).as_ref())
}

fn to_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

/// Computes the lowercase hex SHA-256 hash of `r` with its `hash` field set to `""`.
pub fn compute_hash(r: &Record) -> String {
    let mut clone = r.clone();
    clone.hash = String::new();
    let json = serde_json::to_string(&clone).expect("Record serialization is infallible");
    let digest = Sha256::digest(json.as_bytes());
    to_hex(digest.as_ref())
}

/// Check the chain in the first `max_len` bytes of the file (all of it when
/// `None`). Returns the report and the length of the complete records.
fn scan_log(
    path: &Path,
    truncate_torn: bool,
    max_len: Option<u64>,
) -> Result<(VerifyReport, u64), AuditError> {
    let file = match File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            return Ok((
                VerifyReport {
                    records: 0,
                    last_hash: GENESIS.to_string(),
                },
                0,
            ));
        }
        Err(e) => return Err(AuditError::Io(e)),
    };

    let mut reader = BufReader::new(file.take(max_len.unwrap_or(u64::MAX)));
    let mut buf = Vec::new();
    let mut line_no: u64 = 0;
    let mut seq: u64 = 0;
    let mut last_hash = GENESIS.to_string();
    let mut valid_len: u64 = 0;
    let mut torn = false;

    loop {
        buf.clear();
        let n = reader.read_until(b'\n', &mut buf)?;
        if n == 0 {
            break;
        }
        line_no += 1;

        if !buf.ends_with(b"\n") {
            if truncate_torn {
                torn = true;
                break;
            }
            return Err(AuditError::Corrupt {
                line: line_no,
                reason: "incomplete last line".to_string(),
            });
        }

        let record: Record =
            serde_json::from_slice(&buf[..buf.len() - 1]).map_err(|e| AuditError::Corrupt {
                line: line_no,
                reason: format!("not a record: {e}"),
            })?;
        // The line must be exactly what the agent wrote: an extra field,
        // reordered keys or added spaces would otherwise not change the hash.
        let canonical = serde_json::to_string(&record).expect("Record serialization is infallible");
        if canonical.as_bytes() != &buf[..buf.len() - 1] {
            return Err(AuditError::Corrupt {
                line: line_no,
                reason: "line is not in the form the agent writes".to_string(),
            });
        }

        let expected_seq = seq + 1;
        if record.seq != expected_seq {
            return Err(AuditError::Corrupt {
                line: line_no,
                reason: format!("expected seq {expected_seq}, got {}", record.seq),
            });
        }

        if record.prev != last_hash {
            return Err(AuditError::Corrupt {
                line: line_no,
                reason: format!(
                    "prev hash mismatch: expected {last_hash}, got {}",
                    record.prev
                ),
            });
        }

        let expected_hash = compute_hash(&record);
        if record.hash != expected_hash {
            return Err(AuditError::Corrupt {
                line: line_no,
                reason: format!(
                    "hash mismatch: expected {expected_hash}, got {}",
                    record.hash
                ),
            });
        }

        valid_len += n as u64;
        seq = record.seq;
        last_hash = record.hash;
    }

    drop(reader);

    if torn {
        let rw = OpenOptions::new().read(true).write(true).open(path)?;
        rw.set_len(valid_len)?;
        rw.sync_data()?;
    }

    Ok((
        VerifyReport {
            records: seq,
            last_hash,
        },
        valid_len,
    ))
}

impl AuditLog {
    /// Opens or creates an audit log at `path`, creating parent directories as needed.
    ///
    /// Existing records are verified before opening for append. If the file ends with an
    /// incomplete trailing line without `'\n'`, that torn line is truncated away.
    pub fn open(path: impl Into<PathBuf>) -> Result<AuditLog, AuditError> {
        let path = path.into();
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }

        let (report, len) = scan_log(&path, true, None)?;
        // Records cut from the end leave a shorter chain that still
        // verifies; the head file remembers how far the chain reached.
        if let Some((seq, hash)) = read_head(&head_path(&path))? {
            let cut = seq > report.records || (seq == report.records && hash != report.last_hash);
            if cut {
                return Err(AuditError::Corrupt {
                    line: report.records + 1,
                    reason: format!(
                        "log ends at record {} but it had reached record {seq}; records were removed",
                        report.records
                    ),
                });
            }
        }
        let file = OpenOptions::new().create(true).append(true).open(&path)?;
        if report.records > 0 {
            write_head(&head_path(&path), report.records, &report.last_hash)?;
        }

        Ok(AuditLog {
            path,
            state: Mutex::new(State {
                file,
                len,
                broken: None,
                seq: report.records,
                last_hash: report.last_hash,
            }),
        })
    }

    /// Appends a new record to the audit log, flushes data to disk, and returns the record.
    pub fn append(&self, entry: Entry, time_ms: u64) -> Result<Record, AuditError> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(why) = &state.broken {
            return Err(AuditError::Broken(why.clone()));
        }

        let mut record = Record {
            seq: state.seq + 1,
            time_ms,
            entry,
            prev: state.last_hash.clone(),
            hash: String::new(),
        };
        record.hash = compute_hash(&record);

        let mut line = serde_json::to_string(&record).expect("Record serialization is infallible");
        line.push('\n');

        let written = state
            .file
            .write_all(line.as_bytes())
            .and_then(|()| state.file.sync_data());
        if let Err(e) = written {
            // Take back a partial or unsynced line so the next append does
            // not land after garbage, or a record of something refused
            // stays behind. Through a separate handle: Windows refuses to
            // truncate through one opened for appending.
            let rolled_back = OpenOptions::new()
                .write(true)
                .open(&self.path)
                .and_then(|f| f.set_len(state.len).and_then(|()| f.sync_all()));
            if let Err(r) = rolled_back {
                state.broken = Some(format!("{e}; rollback failed: {r}"));
            }
            return Err(e.into());
        }

        state.len += line.len() as u64;
        state.seq = record.seq;
        state.last_hash = record.hash.clone();
        if let Err(e) = write_head(&head_path(&self.path), record.seq, &record.hash) {
            tracing::warn!("could not update the audit head file: {e}");
        }

        Ok(record)
    }

    /// Returns the filesystem path of this audit log.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Returns the current sequence number and hash of the last appended record.
    pub fn last(&self) -> (u64, String) {
        let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        (state.seq, state.last_hash.clone())
    }

    /// Verify the log on disk against what this process has written: the
    /// chain must be intact and end at the last record appended, so
    /// records removed from the end are caught too.
    pub fn check(&self) -> Result<VerifyReport, AuditError> {
        let (seq, hash, len) = {
            let s = self.state.lock().unwrap_or_else(|e| e.into_inner());
            (s.seq, s.last_hash.clone(), s.len)
        };
        // Only the bytes that existed when we looked, so a record being
        // appended meanwhile is not mistaken for a torn line.
        let (report, _) = scan_log(&self.path, false, Some(len))?;
        if report.records != seq || report.last_hash != hash {
            return Err(AuditError::Corrupt {
                line: report.records + 1,
                reason: format!(
                    "log ends at record {} but this agent has written {seq}; records were removed",
                    report.records
                ),
            });
        }
        Ok(report)
    }
}

/// Copy the log at `from`, as it stands now, to `to` with its head file, and
/// check the copy. Safe while the agent appends. Refuses a log that does not
/// verify or has lost records, so a backup never passes one off as good.
/// A missing log is copied as nothing.
pub fn copy_checked(from: &Path, to: &Path) -> Result<(), AuditError> {
    if !from.exists() {
        return Ok(());
    }
    // The head first: the log is written before it, so it cannot be behind.
    let head = read_head(&head_path(from))?;
    let len = fs::metadata(from)?.len();
    let mut out = File::create(to)?;
    io::copy(&mut File::open(from)?.take(len), &mut out)?;
    out.sync_all()?;
    drop(out);
    // A record being written at this moment is cut off, as at start-up.
    let (report, _) = scan_log(to, true, None)?;
    if let Some((seq, _)) = head {
        if seq > report.records {
            return Err(AuditError::Corrupt {
                line: report.records + 1,
                reason: format!("log ends before record {seq}; records were removed"),
            });
        }
    }
    if report.records > 0 {
        write_head(&head_path(to), report.records, &report.last_hash)?;
    }
    Ok(())
}

/// The file next to the log that holds the last record's seq and hash.
pub fn head_path(log: &Path) -> PathBuf {
    let mut os = log.as_os_str().to_os_string();
    os.push(".head");
    PathBuf::from(os)
}

fn read_head(path: &Path) -> Result<Option<(u64, String)>, AuditError> {
    let text = match fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let mut parts = text.split_whitespace();
    match (parts.next().and_then(|s| s.parse().ok()), parts.next()) {
        (Some(seq), Some(hash)) => Ok(Some((seq, hash.to_string()))),
        _ => Err(AuditError::Corrupt {
            line: 0,
            reason: format!("unreadable head file {}", path.display()),
        }),
    }
}

fn write_head(path: &Path, seq: u64, hash: &str) -> io::Result<()> {
    crate::fsutil::write_atomic(
        path,
        format!(
            "{seq} {hash}
"
        )
        .as_bytes(),
    )
}

/// Verifies the full hash chain and sequence integrity of an audit log file.
///
/// Missing or empty files succeed with `0` records and [`GENESIS`] as `last_hash`.
pub fn verify(path: &Path) -> Result<VerifyReport, AuditError> {
    scan_log(path, false, None).map(|(r, _)| r)
}

/// Reads up to `limit` records with `seq > after_seq` in file order without verifying hashes.
///
/// Returns an empty vector if the file does not exist.
pub fn read_range(path: &Path, after_seq: u64, limit: usize) -> Result<Vec<Record>, AuditError> {
    if limit == 0 {
        return Ok(Vec::new());
    }

    let file = match File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(AuditError::Io(e)),
    };

    let mut reader = BufReader::new(file);
    let mut buf = Vec::new();
    let mut line_no: u64 = 0;
    let mut out = Vec::new();

    loop {
        buf.clear();
        let n = reader.read_until(b'\n', &mut buf)?;
        if n == 0 {
            break;
        }
        line_no += 1;

        if !buf.ends_with(b"\n") {
            // A record still being written; it will be there next time.
            break;
        }

        let record: Record =
            serde_json::from_slice(&buf[..buf.len() - 1]).map_err(|e| AuditError::Corrupt {
                line: line_no,
                reason: format!("not a record: {e}"),
            })?;

        if record.seq > after_seq {
            out.push(record);
            if out.len() >= limit {
                break;
            }
        }
    }

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!("audit-test-{}", uuid::Uuid::new_v4()));
            fs::create_dir_all(&path).expect("create temp test dir");
            Self { path }
        }

        fn file(&self, name: &str) -> PathBuf {
            self.path.join(name)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    fn sample_entry(event: &str, copies: Option<u32>) -> Entry {
        Entry {
            event: event.to_string(),
            actor: Some("operator".to_string()),
            job: Some(uuid::Uuid::new_v4()),
            printer: Some("zebra-01".to_string()),
            template: Some("shipping-4x6".to_string()),
            version: Some(1),
            content_sha256: Some(GENESIS.to_string()),
            copies,
            detail: None,
        }
    }

    #[test]
    fn append_three_and_verify_chain() {
        let dir = TempDir::new();
        let path = dir.file("nested/audit.jsonl");

        assert_eq!(
            verify(&path).expect("verify missing"),
            VerifyReport {
                records: 0,
                last_hash: GENESIS.to_string(),
            }
        );

        let log = AuditLog::open(&path).expect("open log");
        assert_eq!(log.path(), path.as_path());
        assert_eq!(log.last(), (0, GENESIS.to_string()));

        let r1 = log
            .append(sample_entry("job_accepted", Some(2)), 1000)
            .expect("append 1");
        let r2 = log
            .append(sample_entry("job_printed", Some(2)), 2000)
            .expect("append 2");
        let r3 = log
            .append(sample_entry("template_approved", None), 3000)
            .expect("append 3");

        assert_eq!(r1.seq, 1);
        assert_eq!(r1.prev, GENESIS);
        assert_eq!(r1.hash, compute_hash(&r1));

        assert_eq!(r2.seq, 2);
        assert_eq!(r2.prev, r1.hash);
        assert_eq!(r2.hash, compute_hash(&r2));

        assert_eq!(r3.seq, 3);
        assert_eq!(r3.prev, r2.hash);
        assert_eq!(r3.hash, compute_hash(&r3));

        assert_eq!(log.last(), (3, r3.hash.clone()));

        let report = verify(&path).expect("verify ok");
        assert_eq!(
            report,
            VerifyReport {
                records: 3,
                last_hash: r3.hash,
            }
        );
    }

    #[test]
    fn reopen_continues_sequence_and_chain() {
        let dir = TempDir::new();
        let path = dir.file("audit.jsonl");

        let r3 = {
            let log = AuditLog::open(&path).expect("open 1");
            log.append(sample_entry("job_accepted", Some(1)), 100)
                .expect("append 1");
            log.append(sample_entry("job_printed", Some(1)), 200)
                .expect("append 2");
            log.append(sample_entry("job_printed", Some(3)), 300)
                .expect("append 3")
        };

        let log = AuditLog::open(&path).expect("reopen");
        assert_eq!(log.last(), (3, r3.hash.clone()));

        let r4 = log
            .append(sample_entry("template_approved", None), 400)
            .expect("append 4");
        assert_eq!(r4.seq, 4);
        assert_eq!(r4.prev, r3.hash);

        let report = verify(&path).expect("verify after reopen");
        assert_eq!(report.records, 4);
        assert_eq!(report.last_hash, r4.hash);
    }

    #[test]
    fn edit_line_two_fails_verify_at_line_two() {
        let dir = TempDir::new();
        let path = dir.file("audit.jsonl");

        let log = AuditLog::open(&path).expect("open");
        log.append(sample_entry("job_accepted", Some(1)), 100)
            .expect("append 1");
        log.append(sample_entry("job_printed", Some(1)), 200)
            .expect("append 2");
        log.append(sample_entry("template_approved", None), 300)
            .expect("append 3");
        drop(log);

        let content = fs::read_to_string(&path).expect("read");
        let mut lines: Vec<String> = content.lines().map(str::to_string).collect();
        lines[1] = lines[1].replace("job_printed", "job_tampered");
        fs::write(&path, format!("{}\n", lines.join("\n"))).expect("write tampered");

        match verify(&path) {
            Err(AuditError::Corrupt { line, .. }) => assert_eq!(line, 2),
            other => panic!("expected Corrupt on line 2, got {other:?}"),
        }
    }

    #[test]
    fn delete_line_two_fails_verify() {
        let dir = TempDir::new();
        let path = dir.file("audit.jsonl");

        let log = AuditLog::open(&path).expect("open");
        log.append(sample_entry("job_accepted", Some(1)), 100)
            .expect("append 1");
        log.append(sample_entry("job_printed", Some(1)), 200)
            .expect("append 2");
        log.append(sample_entry("template_approved", None), 300)
            .expect("append 3");
        drop(log);

        let content = fs::read_to_string(&path).expect("read");
        let lines: Vec<&str> = content.lines().collect();
        let rewritten = format!("{}\n{}\n", lines[0], lines[2]);
        fs::write(&path, rewritten).expect("write");

        match verify(&path) {
            Err(AuditError::Corrupt { line, .. }) => assert_eq!(line, 2),
            other => panic!("expected Corrupt on line 2, got {other:?}"),
        }
    }

    #[test]
    fn torn_last_line_is_truncated_by_open_and_append_continues() {
        let dir = TempDir::new();
        let path = dir.file("audit.jsonl");

        let r2 = {
            let log = AuditLog::open(&path).expect("open");
            log.append(sample_entry("job_accepted", Some(1)), 100)
                .expect("append 1");
            log.append(sample_entry("job_printed", Some(1)), 200)
                .expect("append 2")
        };

        let mut f = OpenOptions::new()
            .append(true)
            .open(&path)
            .expect("open raw");
        f.write_all(br#"{"seq":3,"time_ms":300,"event":"partial"#)
            .expect("write torn");
        drop(f);

        match verify(&path) {
            Err(AuditError::Corrupt { line, reason }) => {
                assert_eq!(line, 3);
                assert_eq!(reason, "incomplete last line");
            }
            other => panic!("expected incomplete last line error, got {other:?}"),
        }

        let log = AuditLog::open(&path).expect("open recovers torn line");
        assert_eq!(log.last(), (2, r2.hash.clone()));

        let r3 = log
            .append(sample_entry("template_approved", None), 300)
            .expect("append after recovery");
        assert_eq!(r3.seq, 3);
        assert_eq!(r3.prev, r2.hash);

        let report = verify(&path).expect("verify recovered log");
        assert_eq!(report.records, 3);
        assert_eq!(report.last_hash, r3.hash);
    }

    // Maintainer tests.

    fn three(path: &Path) -> AuditLog {
        let log = AuditLog::open(path).expect("open");
        for (i, e) in ["job_accepted", "job_printed", "job_failed"]
            .iter()
            .enumerate()
        {
            log.append(sample_entry(e, Some(1)), i as u64)
                .expect("append");
        }
        log
    }

    fn corrupt_line(r: Result<VerifyReport, AuditError>) -> u64 {
        match r {
            Err(AuditError::Corrupt { line, .. }) => line,
            other => panic!("expected Corrupt, got {other:?}"),
        }
    }

    #[test]
    fn added_field_or_spacing_is_tampering() {
        let dir = TempDir::new();
        let path = dir.file("audit.jsonl");
        drop(three(&path));
        let content = fs::read_to_string(&path).unwrap();
        // serde ignores unknown fields, so the hash alone would not notice.
        let added = content.replacen("{\"seq\":2,", "{\"seq\":2,\"note\":\"ok\",", 1);
        fs::write(&path, &added).unwrap();
        assert_eq!(corrupt_line(verify(&path)), 2);
        let spaced = content.replacen("{\"seq\":3,", "{\"seq\": 3,", 1);
        fs::write(&path, &spaced).unwrap();
        assert_eq!(corrupt_line(verify(&path)), 3);
        // A broken log refuses to open.
        assert!(AuditLog::open(&path).is_err());
    }

    #[test]
    fn check_catches_records_cut_from_the_end() {
        let dir = TempDir::new();
        let path = dir.file("audit.jsonl");
        let log = three(&path);
        assert_eq!(log.check().unwrap().records, 3);
        let content = fs::read_to_string(&path).unwrap();
        let first_two: String = content
            .lines()
            .take(2)
            .map(|l| {
                format!(
                    "{l}
"
                )
            })
            .collect();
        fs::write(&path, first_two).unwrap();
        // The chain that is left is intact, so only the agent's memory of
        // what it wrote shows the loss.
        assert_eq!(verify(&path).unwrap().records, 2);
        assert_eq!(corrupt_line(log.check()), 3);
    }

    #[test]
    fn records_cut_while_the_agent_was_down_are_caught_at_open() {
        let dir = TempDir::new();
        let path = dir.file("audit.jsonl");
        drop(three(&path));
        let content = fs::read_to_string(&path).unwrap();
        let first_two: String = content
            .lines()
            .take(2)
            .map(|l| {
                format!(
                    "{l}
"
                )
            })
            .collect();
        fs::write(&path, first_two).unwrap();
        match AuditLog::open(&path) {
            Err(AuditError::Corrupt { line: 3, reason }) => assert!(reason.contains("removed")),
            other => panic!("expected the cut to be caught, got {other:?}"),
        }
        // A crash after a record was written but before the head was
        // updated is not a cut.
        fs::write(&path, &content).unwrap();
        write_head(&head_path(&path), 2, "whatever").unwrap();
        assert_eq!(AuditLog::open(&path).unwrap().last().0, 3);
    }

    #[test]
    fn sha256_known_answer() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn read_range_paging() {
        let dir = TempDir::new();
        let path = dir.file("audit.jsonl");

        assert!(read_range(&path, 0, 10).expect("missing file").is_empty());

        let log = AuditLog::open(&path).expect("open");
        let mut records = Vec::new();
        for i in 1..=5 {
            let rec = log
                .append(sample_entry(&format!("ev_{i}"), Some(i)), u64::from(i) * 10)
                .expect("append");
            records.push(rec);
        }

        let page1 = read_range(&path, 0, 2).expect("page 1");
        assert_eq!(page1, records[0..2]);

        let page2 = read_range(&path, page1[1].seq, 2).expect("page 2");
        assert_eq!(page2, records[2..4]);

        let page3 = read_range(&path, page2[1].seq, 2).expect("page 3");
        assert_eq!(page3, records[4..5]);

        let page4 = read_range(&path, page3[0].seq, 2).expect("page 4");
        assert!(page4.is_empty());
    }
}

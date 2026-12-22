// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2026 ANOO Intelligence, LLC

//! Backups of everything a site cannot recreate: the config, the approved
//! templates, the audit log and the print jobs on disk.
//!
//! The agent makes one by itself the first time a different version starts
//! on existing data, before it opens that data; `anoomark-agent backup` and
//! `restore` do it by hand. A backup is a plain folder with a manifest of
//! SHA-256 sums, and is checked before it counts. Restoring sets the
//! current data aside; it never deletes any. See `docs/backup-restore.md`.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::net::TcpListener;
use std::path::{Component, Path, PathBuf};

use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};

use crate::audit::{self, AuditLog};
use crate::config::Config;
use crate::fsutil::{sync_dir, write_atomic};
use crate::job::now_ms;
use crate::store::TemplateStore;

const MANIFEST: &str = "manifest.json";
const CONFIG: &str = "agent.toml";
const STORE: &str = "template-store";
const TEMPLATES: &str = "templates";
const AUDIT: &str = "audit.jsonl";
const SPOOL: &str = "spool";
/// File in `backup_dir` naming the version that last ran on this data.
const MARKER: &str = "last-version";

/// What a backup holds, written last.
#[derive(Debug, Serialize, Deserialize)]
struct Manifest {
    /// Version of the agent that made the backup.
    agent_version: String,
    created_ms: u64,
    reason: String,
    /// Path inside the backup (with `/`) to lowercase hex SHA-256.
    files: BTreeMap<String, String>,
}

/// Back up before this version first touches data another version wrote.
/// Returns the backup's folder, if one was needed.
pub fn before_new_version(config: &Config, config_path: &Path) -> Result<Option<PathBuf>> {
    let marker = config.backup_dir.join(MARKER);
    let current = env!("CARGO_PKG_VERSION");
    let last = match fs::read_to_string(&marker) {
        Ok(t) => Some(t.trim().to_owned()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(e).with_context(|| format!("reading {}", marker.display())),
    };
    if last.as_deref() == Some(current) {
        return Ok(None);
    }
    let made = if has_data(config)? {
        let from = last.as_deref().unwrap_or("unknown");
        Some(create(
            config,
            config_path,
            &format!("upgrade from {from} to {current}"),
        )?)
    } else {
        None
    };
    fs::create_dir_all(&config.backup_dir)?;
    write_atomic(&marker, current.as_bytes())
        .with_context(|| format!("writing {}", marker.display()))?;
    Ok(made)
}

/// Whether there is anything on disk that only this agent has.
fn has_data(config: &Config) -> Result<bool> {
    let any = |dir: &Path| -> Result<bool> { Ok(!list(dir)?.is_empty()) };
    Ok(config.audit_file.exists() || any(&config.template_store)? || any(&config.spool_dir)?)
}

/// Make a backup in a new folder under `backup_dir` and check it. Safe
/// while the agent runs.
pub fn create(config: &Config, config_path: &Path, reason: &str) -> Result<PathBuf> {
    ensure!(
        has_data(config)?,
        "nothing to back up: no template store, audit log or spool at {}, {} or {}. Relative paths in the config start from the current folder; run this where the agent runs",
        config.template_store.display(),
        config.audit_file.display(),
        config.spool_dir.display()
    );
    let root = &config.backup_dir;
    fs::create_dir_all(root).with_context(|| format!("creating {}", root.display()))?;
    match_owner(root)?;
    let created_ms = now_ms();
    let name = format!("{}-v{}", utc_stamp(created_ms), env!("CARGO_PKG_VERSION"));
    let partial = root.join(format!(".partial-{name}-{}", std::process::id()));
    fs::create_dir(&partial).with_context(|| format!("creating {}", partial.display()))?;
    private(&partial)?;

    let filled = fill(config, config_path, &partial, created_ms, reason);
    if let Err(e) = filled {
        // Only the folder made above, a few lines ago.
        let _ = fs::remove_dir_all(&partial);
        return Err(e.context("the backup was not made"));
    }
    match_owner_tree(&partial, root)?;
    let mut dir = root.join(&name);
    let mut n = 2;
    while dir.exists() {
        dir = root.join(format!("{name}-{n}"));
        n += 1;
    }
    fs::rename(&partial, &dir)?;
    sync_dir(root)?;
    Ok(dir)
}

fn fill(
    config: &Config,
    config_path: &Path,
    to: &Path,
    created_ms: u64,
    reason: &str,
) -> Result<()> {
    copy(config_path, &to.join(CONFIG))?;

    copy_dir(&config.template_store, &to.join(STORE), false)?;
    TemplateStore::open(to.join(STORE)).map_err(|e| anyhow::anyhow!("template store: {e}"))?;

    if let Some(dir) = &config.templates_dir {
        for rel in list(dir)? {
            if rel.components().count() == 1 && rel.extension().is_some_and(|e| e == "json") {
                copy(&dir.join(&rel), &to.join(TEMPLATES).join(&rel))?;
            }
        }
    }

    audit::copy_checked(&config.audit_file, &to.join(AUDIT))
        .map_err(|e| anyhow::anyhow!("{}: {e}", config.audit_file.display()))?;

    // Jobs come and go while the agent runs, so one may vanish meanwhile.
    copy_dir(&config.spool_dir, &to.join(SPOOL), true)?;

    let mut files = BTreeMap::new();
    for rel in list(to)? {
        files.insert(slashed(&rel)?, hash_file(&to.join(&rel))?);
    }
    let manifest = Manifest {
        agent_version: env!("CARGO_PKG_VERSION").into(),
        created_ms,
        reason: reason.into(),
        files,
    };
    write_atomic(&to.join(MANIFEST), &serde_json::to_vec_pretty(&manifest)?)?;
    Ok(())
}

/// Check a backup against its manifest.
fn check(from: &Path) -> Result<Manifest> {
    let path = from.join(MANIFEST);
    let bytes = fs::read(&path)
        .with_context(|| format!("{} is not a backup: reading {MANIFEST}", from.display()))?;
    let manifest: Manifest = serde_json::from_slice(&bytes)?;
    for (rel, sha) in &manifest.files {
        ensure!(
            Path::new(rel)
                .components()
                .all(|c| matches!(c, Component::Normal(_))),
            "the backup's manifest names a file outside it: {rel}"
        );
        let found = hash_file(&from.join(rel)).with_context(|| format!("backup file {rel}"))?;
        ensure!(
            &found == sha,
            "backup file {rel} is damaged (its SHA-256 differs)"
        );
    }
    for rel in list(from)? {
        let rel = slashed(&rel)?;
        ensure!(
            rel == MANIFEST || manifest.files.contains_key(&rel),
            "the backup holds a file its manifest does not list: {rel}"
        );
    }
    Ok(manifest)
}

/// Put templates back from a backup, and the audit log if the current one
/// is missing or damaged. Current files are renamed, never deleted. Jobs
/// are not queued again, because most will have printed since. Returns the
/// lines to show the operator.
pub fn restore(config: &Config, from: &Path) -> Result<Vec<String>> {
    // Held until the end, so the agent cannot start half way through.
    let _port = match TcpListener::bind(config.listen) {
        Ok(l) => Some(l),
        Err(e) if e.kind() == io::ErrorKind::AddrInUse => bail!(
            "{} is in use: stop the agent before restoring",
            config.listen
        ),
        Err(_) => None,
    };
    let manifest = check(from)?;
    let stamp = utc_stamp(now_ms());
    let aside = |p: &Path| suffixed(p, &format!(".before-restore-{stamp}"));

    // The current audit log has newer records than the backup: keep it
    // unless it is unusable.
    let audit_problem = if config.audit_file.exists() {
        AuditLog::open(&config.audit_file)
            .err()
            .map(|e| e.to_string())
    } else {
        Some("missing".into())
    };

    // The head file is there exactly when the backed up log has records.
    let saved_audit = audit::head_path(&from.join(AUDIT)).exists();
    if let Some(why) = &audit_problem {
        ensure!(
            saved_audit || !config.audit_file.exists(),
            "the audit log is damaged ({why}) and this backup holds none; use another backup, or move {} away to start a new log",
            config.audit_file.display()
        );
    }

    let mut swaps: Vec<(PathBuf, PathBuf)> = Vec::new(); // (staged, target)
    let mut plan = vec![(from.join(STORE), config.template_store.clone())];
    if let Some(dir) = &config.templates_dir {
        if from.join(TEMPLATES).exists() {
            plan.push((from.join(TEMPLATES), dir.clone()));
        }
    }
    if audit_problem.is_some() && saved_audit {
        plan.push((from.join(AUDIT), config.audit_file.clone()));
        plan.push((
            audit::head_path(&from.join(AUDIT)),
            audit::head_path(&config.audit_file),
        ));
    }
    for (src, target) in plan {
        let staged = suffixed(&target, &format!(".restoring-{stamp}"));
        if src.is_dir() {
            copy_dir(&src, &staged, false)?;
        } else if src.is_file() {
            copy(&src, &staged)?;
        } else {
            fs::create_dir_all(&staged)?; // a backup with no templates
        }
        match_owner_tree(&staged, parent(&target))?;
        swaps.push((staged, target));
    }

    // Swap everything, or put everything back.
    let mut done: Vec<(&PathBuf, &PathBuf, bool)> = Vec::new();
    for (staged, target) in &swaps {
        let had = target.exists();
        let swapped = (|| -> io::Result<()> {
            if had {
                fs::rename(target, aside(target))?;
            }
            fs::rename(staged, target).inspect_err(|_| {
                if had {
                    let _ = fs::rename(aside(target), target);
                }
            })
        })();
        if let Err(e) = swapped {
            for (staged, target, had) in done.iter().rev() {
                let _ = fs::rename(target, staged);
                if *had {
                    let _ = fs::rename(aside(target), target);
                }
            }
            return Err(e).with_context(|| {
                format!(
                    "replacing {}; the current data was put back",
                    target.display()
                )
            });
        }
        done.push((staged, target, had));
        sync_dir(parent(target))?;
    }

    let mut lines = vec![format!(
        "restored the backup of {} (agent {}, {})",
        utc_stamp(manifest.created_ms),
        manifest.agent_version,
        manifest.reason
    )];
    for (_, target, had) in &done {
        lines.push(format!("restored {}", target.display()));
        if *had {
            lines.push(format!(
                "  the previous one is kept at {}",
                aside(target).display()
            ));
        }
    }
    let old_store = aside(&config.template_store);
    if old_store.exists() {
        for rel in list(&old_store)? {
            let name = slashed(&rel)?;
            if let Some(v) = name.strip_suffix(".meta.json") {
                if !config.template_store.join(&rel).exists() {
                    lines.push(format!(
                        "note: template version {v} is newer than the backup and is not in use; submit it again if you need it"
                    ));
                }
            }
        }
    }
    match &audit_problem {
        Some(why) => lines.push(format!(
            "the audit log was {why}: records written after the backup are only in the file kept aside"
        )),
        None => lines.push("the audit log is intact and was left as it is".into()),
    }
    let jobs = manifest
        .files
        .keys()
        .filter(|f| f.starts_with("spool/") && f.ends_with(".json"))
        .count();
    if jobs > 0 {
        lines.push(format!(
            "{jobs} print job file(s) in the backup were not queued again; they are in {}",
            from.join(SPOOL).display()
        ));
    }

    TemplateStore::open(&config.template_store).map_err(|e| anyhow::anyhow!("{e}"))?;
    let log = AuditLog::open(&config.audit_file).map_err(|e| anyhow::anyhow!("{e}"))?;
    log.append(
        audit::Entry {
            event: "data_restored".into(),
            detail: Some(format!(
                "templates restored from the backup of {} (agent {}); audit log {}",
                utc_stamp(manifest.created_ms),
                manifest.agent_version,
                audit_problem.as_deref().map_or("kept", |_| "restored too"),
            )),
            ..Default::default()
        },
        now_ms(),
    )
    .map_err(|e| anyhow::anyhow!("{e}"))?;
    // `append` may have just created these as the user running the command.
    for p in [
        config.audit_file.clone(),
        audit::head_path(&config.audit_file),
    ] {
        if p.exists() {
            match_owner(&p)?;
        }
    }
    Ok(lines)
}

fn parent(p: &Path) -> &Path {
    match p.parent() {
        Some(d) if !d.as_os_str().is_empty() => d,
        _ => Path::new("."),
    }
}

fn suffixed(p: &Path, suffix: &str) -> PathBuf {
    let mut os = p.as_os_str().to_os_string();
    os.push(suffix);
    PathBuf::from(os)
}

fn slashed(rel: &Path) -> Result<String> {
    let parts: Option<Vec<&str>> = rel.iter().map(|c| c.to_str()).collect();
    Ok(parts
        .with_context(|| format!("file name is not Unicode: {}", rel.display()))?
        .join("/"))
}

fn hash_file(p: &Path) -> io::Result<String> {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let mut h = Sha256::new();
    let mut file = fs::File::open(p)?;
    let mut buf = vec![0; 64 * 1024];
    loop {
        match file.read(&mut buf)? {
            0 => break,
            n => h.update(&buf[..n]),
        }
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Regular files under `dir`, as relative paths, without the temporary
/// files of writes in progress. A missing folder has none.
fn list(dir: &Path) -> Result<Vec<PathBuf>> {
    fn walk(dir: &Path, rel: &Path, out: &mut Vec<PathBuf>) -> io::Result<()> {
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let rel = rel.join(entry.file_name());
            let kind = entry.file_type()?;
            if kind.is_dir() {
                walk(&entry.path(), &rel, out)?;
            } else if kind.is_file() && rel.extension().is_none_or(|e| e != "tmp") {
                out.push(rel);
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    match walk(dir, Path::new(""), &mut out) {
        Err(e) if e.kind() == io::ErrorKind::NotFound && !dir.exists() => {}
        r => r.with_context(|| format!("reading {}", dir.display()))?,
    }
    out.sort();
    Ok(out)
}

fn copy(from: &Path, to: &Path) -> Result<()> {
    let go = || -> io::Result<()> {
        fs::create_dir_all(parent(to))?;
        let mut out = fs::File::create(to)?;
        io::copy(&mut fs::File::open(from)?, &mut out)?;
        out.sync_all()
    };
    go().with_context(|| format!("copying {} to {}", from.display(), to.display()))
}

fn copy_dir(from: &Path, to: &Path, may_vanish: bool) -> Result<()> {
    fs::create_dir_all(to)?;
    for rel in list(from)? {
        match copy(&from.join(&rel), &to.join(&rel)) {
            Err(_) if may_vanish && !from.join(&rel).exists() => {
                let _ = fs::remove_file(to.join(&rel));
            }
            r => r?,
        }
    }
    Ok(())
}

/// Backups hold the config (webhook addresses) and label data.
fn private(dir: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    }
    #[cfg(not(unix))]
    let _ = dir; // inherits the data folder's access list
    Ok(())
}

/// Give `p` the owner of the folder it is in, so that files made by root
/// (`sudo anoomark-agent restore`) stay usable by the service account.
fn match_owner(p: &Path) -> Result<()> {
    match_owner_tree(p, parent(p))
}

fn match_owner_tree(p: &Path, like: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{chown, MetadataExt};
        let want = fs::metadata(like)?;
        let have = fs::metadata(p)?;
        if (want.uid(), want.gid()) != (have.uid(), have.gid()) {
            match chown(p, Some(want.uid()), Some(want.gid())) {
                // Not root: the files are already the caller's own.
                Err(e) if e.kind() == io::ErrorKind::PermissionDenied => return Ok(()),
                r => r.with_context(|| format!("changing the owner of {}", p.display()))?,
            }
        }
        if have.is_dir() {
            for entry in fs::read_dir(p)? {
                let entry = entry?;
                if !entry.file_type()?.is_symlink() {
                    match_owner_tree(&entry.path(), like)?;
                }
            }
        }
    }
    #[cfg(not(unix))]
    let _ = (p, like);
    Ok(())
}

/// `20261222T074500Z`, for folder names that sort by time.
fn utc_stamp(ms: u64) -> String {
    let secs = ms / 1000;
    let (h, m, s) = (secs / 3600 % 24, secs / 60 % 60, secs % 60);
    // Days to civil date, counting years from 1 March 0000.
    let z = secs / 86_400 + 719_468;
    let era = z / 146_097;
    let doe = z % 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + u64::from(month <= 2);
    format!("{year:04}{month:02}{day:02}T{h:02}{m:02}{s:02}Z")
}

#[cfg(test)]
mod tests {
    use super::*;

    const V1: &str = r#"{"name":"t","width_mm":50,"height_mm":25,"elements":[{"type":"text","x_mm":2,"y_mm":2,"height_mm":3,"content":"one"}]}"#;

    /// A site with an approved template, one audit record and one job file.
    fn site(dir: &Path) -> (Config, PathBuf) {
        let path = dir.join("agent.toml");
        let q = |s: &str| format!("{:?}", dir.join(s).to_str().unwrap());
        let text = format!(
            "listen = \"127.0.0.1:0\"\nspool_dir = {}\ntemplate_store = {}\naudit_file = {}\nbackup_dir = {}\n",
            q("spool"), q("template-store"), q("audit.jsonl"), q("backups")
        );
        fs::write(&path, &text).unwrap();
        let c = Config::from_toml(&text).unwrap();
        let store = TemplateStore::open(&c.template_store).unwrap();
        store.create_draft("bin", V1, "priya", None, 1).unwrap();
        store.approve("bin", 1, "sam", None, 2).unwrap();
        event(&c, "template_approved");
        fs::create_dir_all(c.spool_dir.join("failed")).unwrap();
        fs::write(c.spool_dir.join("failed/j.json"), "{}").unwrap();
        (c, path)
    }

    fn event(c: &Config, name: &str) {
        let e = audit::Entry {
            event: name.into(),
            ..Default::default()
        };
        AuditLog::open(&c.audit_file).unwrap().append(e, 1).unwrap();
    }

    #[test]
    fn a_new_version_backs_up_once_before_it_starts() {
        let t = tempfile::tempdir().unwrap();
        let (c, path) = site(t.path());
        // No marker: data from a version that made no backups.
        let b = before_new_version(&c, &path).unwrap().expect("a backup");
        assert_eq!(check(&b).unwrap().files.len(), 6);
        assert!(before_new_version(&c, &path).unwrap().is_none());
        fs::write(c.backup_dir.join(MARKER), "0.0.1").unwrap();
        let b = before_new_version(&c, &path).unwrap().expect("a backup");
        assert!(check(&b).unwrap().reason.starts_with("upgrade from 0.0.1"));
    }

    #[test]
    fn a_fresh_install_needs_no_backup() {
        let t = tempfile::tempdir().unwrap();
        let (mut c, path) = site(t.path());
        c.template_store = t.path().join("none");
        c.audit_file = t.path().join("none.jsonl");
        c.spool_dir = t.path().join("no-spool");
        assert!(before_new_version(&c, &path).unwrap().is_none());
        assert!(
            create(&c, &path, "x").is_err(),
            "an empty backup is an error"
        );
    }

    #[test]
    fn a_damaged_template_is_recovered_and_the_audit_log_kept() {
        let t = tempfile::tempdir().unwrap();
        let (c, path) = site(t.path());
        let b = create(&c, &path, "test").unwrap();
        event(&c, "job_printed");
        let store = TemplateStore::open(&c.template_store).unwrap();
        store.create_draft("bin", V1, "priya", None, 3).unwrap();
        let file = c.template_store.join("bin/1.json");
        fs::write(&file, "garbage").unwrap();
        assert!(TemplateStore::open(&c.template_store).is_err());

        let said = restore(&c, &b).unwrap().join("\n");
        assert_eq!(fs::read_to_string(&file).unwrap(), V1);
        let store = TemplateStore::open(&c.template_store).unwrap();
        assert_eq!(store.approved("bin").unwrap().version, 1);
        assert!(said.contains("template version bin/2 is newer"), "{said}");
        assert!(said.contains("left as it is"), "{said}");
        // Two events and the restore.
        assert_eq!(audit::verify(&c.audit_file).unwrap().records, 3);
        // The damaged file is still there to look at.
        let kept = fs::read_dir(t.path())
            .unwrap()
            .map(|e| e.unwrap().path())
            .find(|p| {
                p.to_str()
                    .unwrap()
                    .contains("template-store.before-restore-")
            })
            .unwrap();
        assert_eq!(
            fs::read_to_string(kept.join("bin/1.json")).unwrap(),
            "garbage"
        );
    }

    #[test]
    fn a_damaged_audit_log_is_restored_and_kept_aside() {
        let t = tempfile::tempdir().unwrap();
        let (c, path) = site(t.path());
        let b = create(&c, &path, "test").unwrap();
        fs::write(&c.audit_file, "garbage\n").unwrap();
        // A log that does not verify is never backed up as if it were good.
        assert!(create(&c, &path, "test").is_err());
        restore(&c, &b).unwrap();
        assert_eq!(audit::verify(&c.audit_file).unwrap().records, 2);
        assert!(!fs::read_dir(&c.backup_dir).unwrap().any(|e| e
            .unwrap()
            .file_name()
            .to_str()
            .unwrap()
            .starts_with(".partial")));
    }

    #[test]
    fn records_cut_from_the_audit_log_are_not_hidden_by_a_backup() {
        let t = tempfile::tempdir().unwrap();
        let (c, path) = site(t.path());
        event(&c, "job_printed");
        let text = fs::read_to_string(&c.audit_file).unwrap();
        let first = text.lines().next().unwrap();
        fs::write(&c.audit_file, format!("{first}\n")).unwrap();
        assert!(create(&c, &path, "test").is_err());
    }

    #[test]
    fn a_damaged_backup_is_refused_and_nothing_changes() {
        let t = tempfile::tempdir().unwrap();
        let (c, path) = site(t.path());
        let b = create(&c, &path, "test").unwrap();
        fs::write(b.join("template-store/bin/1.json"), "x").unwrap();
        let err = restore(&c, &b).unwrap_err().to_string();
        assert!(err.contains("damaged"), "{err}");
        assert!(TemplateStore::open(&c.template_store).is_ok());
    }

    #[test]
    fn restore_needs_the_agent_stopped() {
        let t = tempfile::tempdir().unwrap();
        let (mut c, path) = site(t.path());
        let b = create(&c, &path, "test").unwrap();
        let running = TcpListener::bind("127.0.0.1:0").unwrap();
        c.listen = running.local_addr().unwrap();
        let err = restore(&c, &b).unwrap_err().to_string();
        assert!(err.contains("stop the agent"), "{err}");
    }

    #[test]
    fn stamps() {
        assert_eq!(utc_stamp(0), "19700101T000000Z");
        assert_eq!(utc_stamp(951_782_400_000), "20000229T000000Z");
        assert_eq!(utc_stamp(1_797_925_437_000), "20261222T074357Z");
    }
}

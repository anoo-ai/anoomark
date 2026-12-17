// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2026 ANOO Intelligence, LLC

//! Versioned label-template store with four-eyes approval.
//!
//! Every change is a new numbered version that starts as a draft; someone
//! other than its author must approve it before it prints. Approved
//! versions are never edited. See `docs/template-approvals.md`.
//!
//! First draft by Gemini 4 Neon (agy); reviewed and hardened by the
//! maintainer (see `docs/ai-provenance.md`).

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use anoomark_core::Template;
use serde::{Deserialize, Serialize};

use crate::audit::sha256_hex;

const MAX_TEMPLATE_BYTES: usize = 4 * 1024 * 1024;

/// Lifecycle state of a stored template version.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VersionState {
    /// Newly created version awaiting review and approval.
    Draft,
    /// Active version approved for label printing.
    Approved,
    /// Draft version rejected by a reviewer or withdrawn by its author.
    Rejected,
    /// Previously approved version replaced by a newer approved version.
    Superseded,
}

/// Metadata recorded for a single version of a label template.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VersionMeta {
    /// Monotonically increasing version number starting at 1.
    pub version: u32,
    /// Current lifecycle state of this version.
    pub state: VersionState,
    /// Lowercase hex SHA-256 digest of the stored template JSON text.
    pub sha256: String,
    /// Identity of the user who created this draft version.
    pub author: String,
    /// Creation timestamp in milliseconds since the Unix epoch.
    pub created_ms: u64,
    /// Optional note provided by the author when creating the draft.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Identity of the user who approved or rejected this version.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reviewer: Option<String>,
    /// Review timestamp in milliseconds since the Unix epoch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reviewed_ms: Option<u64>,
    /// Optional note provided by the reviewer during approval or rejection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review_note: Option<String>,
}

/// Errors returned by [`TemplateStore`] operations.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    /// The template name does not satisfy [`valid_name`].
    #[error(
        "invalid template name `{0}`: use 1-64 lower-case letters, digits, '-', '_' or '.', starting with a letter or digit and not ending with '.'"
    )]
    InvalidName(String),
    /// The template JSON or metadata could not be parsed or failed validation.
    #[error("invalid template: {0}")]
    Invalid(String),
    /// The requested template or version does not exist in the store.
    #[error("template `{name}` has no such version")]
    NotFound {
        /// Template name that was looked up.
        name: String,
        /// Specific version number, if one was requested.
        version: Option<u32>,
    },
    /// An approval or rejection was attempted on a version that is not a draft.
    #[error("version {version} is {state:?}, not a draft")]
    NotDraft {
        /// Version number that was targeted.
        version: u32,
        /// Actual state of that version.
        state: VersionState,
    },
    /// The draft is older than the approved version; approving it would
    /// roll the label back. Create a new version from it instead.
    #[error("version {version} is older than the approved version {approved}; submit it again as a new version to roll back")]
    Stale {
        /// Version that was targeted.
        version: u32,
        /// The approved version.
        approved: u32,
    },
    /// The author of a draft attempted to approve their own version.
    #[error("four-eyes rule: the author of a version cannot approve it")]
    SelfApproval,
    /// The on-disk JSON file does not match the SHA-256 recorded in its metadata.
    #[error("template `{name}` version {version} does not match its recorded SHA-256")]
    Tampered {
        /// Template name whose file failed integrity verification.
        name: String,
        /// Version number whose file failed integrity verification.
        version: u32,
    },
    /// The submitted template JSON exceeds the 4 MiB size limit.
    #[error("template JSON is larger than 4 MiB")]
    TooLarge,
    /// Underlying filesystem I/O error.
    #[error("template store i/o: {0}")]
    Io(#[from] std::io::Error),
}

/// Returns `true` if `name` is a valid template name.
///
/// Valid names are 1 to 64 lower-case ASCII letters, digits, `'-'`, `'_'`
/// or `'.'`, start with a letter or digit and do not end with `'.'`.
/// Names become directory names, so upper case (`Bin` and `bin` are one
/// folder on Windows and macOS), a trailing dot (dropped by Windows) and
/// Windows device names (`con`, `nul`, `com1`, ...) are refused.
pub fn valid_name(name: &str) -> bool {
    let Some(first) = name.bytes().next() else {
        return false;
    };
    if name.len() > 64
        || !(first.is_ascii_lowercase() || first.is_ascii_digit())
        || name.ends_with('.')
    {
        return false;
    }
    if !name
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_' | b'.'))
    {
        return false;
    }
    let stem = name.split('.').next().unwrap_or(name);
    let device = matches!(stem, "con" | "prn" | "aux" | "nul")
        || ((stem.starts_with("com") || stem.starts_with("lpt"))
            && stem.len() == 4
            && stem.as_bytes()[3].is_ascii_digit());
    !device
}

/// The currently approved version of a label template, ready for printing.
#[derive(Debug, Clone)]
pub struct Approved {
    /// Version number of the approved template.
    pub version: u32,
    /// Lowercase hex SHA-256 digest of the stored template JSON text.
    pub sha256: String,
    /// Parsed label template.
    pub template: Template,
}

#[derive(Debug)]
struct Stored {
    meta: VersionMeta,
    json: String,
    template: Template,
}

/// Versioned, on-disk label template store enforcing four-eyes approval.
#[derive(Debug)]
pub struct TemplateStore {
    dir: PathBuf,
    inner: Mutex<BTreeMap<String, Vec<Stored>>>,
}

impl TemplateStore {
    /// Opens or initializes a template store at `dir`, verifying all stored versions.
    pub fn open(dir: impl Into<PathBuf>) -> Result<Self, StoreError> {
        let dir = dir.into();
        fs::create_dir_all(&dir)?;

        let mut map = BTreeMap::new();

        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            if !entry.file_type()?.is_dir() {
                continue;
            }
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if !valid_name(&name) {
                continue;
            }

            let template_dir = entry.path();
            let mut versions = Vec::new();

            for file_entry in fs::read_dir(&template_dir)? {
                let file_entry = file_entry?;
                if !file_entry.file_type()?.is_file() {
                    continue;
                }
                let file_name = file_entry.file_name();
                let Some(file_name_str) = file_name.to_str() else {
                    continue;
                };
                if file_name_str.ends_with(".tmp") {
                    continue;
                }
                let Some(num_str) = file_name_str.strip_suffix(".meta.json") else {
                    continue;
                };
                // Canonical form only: `01` or `+1` would be a second version 1.
                let Ok(version) = num_str.parse::<u32>() else {
                    continue;
                };
                if version.to_string() != num_str {
                    return Err(StoreError::Invalid(format!(
                        "template `{name}`: unexpected file {file_name_str}"
                    )));
                }

                let meta_bytes = fs::read(file_entry.path())?;
                let meta: VersionMeta = serde_json::from_slice(&meta_bytes).map_err(|err| {
                    StoreError::Invalid(format!(
                        "template `{name}` version {version} metadata: {err}"
                    ))
                })?;
                if meta.version != version {
                    return Err(StoreError::Invalid(format!(
                        "template `{name}` version {version} metadata version mismatch: {}",
                        meta.version
                    )));
                }

                let json_path = template_dir.join(format!("{version}.json"));
                let json_bytes = fs::read(&json_path)?;
                if sha256_hex(&json_bytes) != meta.sha256 {
                    return Err(StoreError::Tampered {
                        name: name.clone(),
                        version,
                    });
                }
                let json = String::from_utf8(json_bytes).map_err(|err| {
                    StoreError::Invalid(format!("template `{name}` version {version}: {err}"))
                })?;
                let template = Template::from_json(&json)
                    .and_then(|t| t.validate().map(|()| t))
                    .map_err(|err| {
                        StoreError::Invalid(format!("template `{name}` version {version}: {err}"))
                    })?;

                versions.push(Stored {
                    meta,
                    json,
                    template,
                });
            }

            if versions.is_empty() {
                continue;
            }

            versions.sort_by_key(|s| s.meta.version);

            let highest_approved = versions
                .iter()
                .rev()
                .find(|s| s.meta.state == VersionState::Approved)
                .map(|s| s.meta.version);

            if let Some(keep_version) = highest_approved {
                for stored in &mut versions {
                    if stored.meta.state == VersionState::Approved
                        && stored.meta.version != keep_version
                    {
                        stored.meta.state = VersionState::Superseded;
                        let meta_path =
                            template_dir.join(format!("{}.meta.json", stored.meta.version));
                        write_meta_atomic(&meta_path, &stored.meta)?;
                    }
                }
            }

            map.insert(name, versions);
        }

        Ok(Self {
            dir,
            inner: Mutex::new(map),
        })
    }

    /// Returns all template names in the store, sorted lexicographically.
    pub fn names(&self) -> Vec<String> {
        self.lock().keys().cloned().collect()
    }

    /// Returns metadata for all versions of `name`, sorted by version number.
    pub fn versions(&self, name: &str) -> Option<Vec<VersionMeta>> {
        self.lock()
            .get(name)
            .map(|list| list.iter().map(|s| s.meta.clone()).collect())
    }

    /// Returns the metadata and exact stored JSON text for `name` at `version`.
    pub fn get(&self, name: &str, version: u32) -> Option<(VersionMeta, String)> {
        self.lock().get(name).and_then(|list| {
            list.iter()
                .find(|s| s.meta.version == version)
                .map(|s| (s.meta.clone(), s.json.clone()))
        })
    }

    /// Returns the currently approved version of `name`, if one exists.
    pub fn approved(&self, name: &str) -> Option<Approved> {
        // The highest, should a crash between the two writes of an
        // approval have left two approved versions.
        self.lock().get(name).and_then(|list| {
            list.iter()
                .rev()
                .find(|s| s.meta.state == VersionState::Approved)
                .map(|s| Approved {
                    version: s.meta.version,
                    sha256: s.meta.sha256.clone(),
                    template: s.template.clone(),
                })
        })
    }

    /// Validates `json` and persists a new draft version for `name`.
    pub fn create_draft(
        &self,
        name: &str,
        json: &str,
        author: &str,
        note: Option<String>,
        now_ms: u64,
    ) -> Result<VersionMeta, StoreError> {
        if !valid_name(name) {
            return Err(StoreError::InvalidName(name.to_owned()));
        }
        if json.len() > MAX_TEMPLATE_BYTES {
            return Err(StoreError::TooLarge);
        }

        // Parse and check before taking the lock that printing waits on.
        let template =
            Template::from_json(json).map_err(|err| StoreError::Invalid(err.to_string()))?;
        template
            .validate()
            .map_err(|err| StoreError::Invalid(err.to_string()))?;

        let mut guard = self.lock();

        let next_version = match guard.get(name).and_then(|list| list.last()) {
            Some(last) => last.meta.version.checked_add(1).ok_or_else(|| {
                StoreError::Invalid(format!("template `{name}` version number overflow"))
            })?,
            None => 1,
        };

        let meta = VersionMeta {
            version: next_version,
            state: VersionState::Draft,
            sha256: sha256_hex(json.as_bytes()),
            author: author.to_owned(),
            created_ms: now_ms,
            note,
            reviewer: None,
            reviewed_ms: None,
            review_note: None,
        };

        let template_dir = self.dir.join(name);
        fs::create_dir_all(&template_dir)?;
        // Never overwrite a recorded version, whatever the memory says.
        let meta_path = template_dir.join(format!("{next_version}.meta.json"));
        if meta_path.exists() {
            return Err(StoreError::Io(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("{} already exists", meta_path.display()),
            )));
        }
        write_atomic(
            &template_dir.join(format!("{next_version}.json")),
            json.as_bytes(),
        )?;
        write_meta_atomic(
            &template_dir.join(format!("{next_version}.meta.json")),
            &meta,
        )?;

        guard.entry(name.to_owned()).or_default().push(Stored {
            meta: meta.clone(),
            json: json.to_owned(),
            template,
        });

        Ok(meta)
    }

    /// Approves a draft version under the four-eyes rule, superseding any previously approved version.
    ///
    /// Returns the updated metadata and the version number of the superseded version, if any.
    pub fn approve(
        &self,
        name: &str,
        version: u32,
        reviewer: &str,
        note: Option<String>,
        now_ms: u64,
    ) -> Result<(VersionMeta, Option<u32>), StoreError> {
        let mut guard = self.lock();

        let list = guard.get_mut(name).ok_or_else(|| StoreError::NotFound {
            name: name.to_owned(),
            version: Some(version),
        })?;
        let target_idx = list
            .iter()
            .position(|s| s.meta.version == version)
            .ok_or_else(|| StoreError::NotFound {
                name: name.to_owned(),
                version: Some(version),
            })?;

        let current_state = list[target_idx].meta.state;
        if current_state != VersionState::Draft {
            return Err(StoreError::NotDraft {
                version,
                state: current_state,
            });
        }
        if list[target_idx].meta.author == reviewer {
            return Err(StoreError::SelfApproval);
        }
        if let Some(approved) = list
            .iter()
            .rev()
            .find(|s| s.meta.state == VersionState::Approved)
            .map(|s| s.meta.version)
        {
            if approved > version {
                return Err(StoreError::Stale { version, approved });
            }
        }

        let template_dir = self.dir.join(name);
        let disk_json = fs::read(template_dir.join(format!("{version}.json")))?;
        if sha256_hex(&disk_json) != list[target_idx].meta.sha256 {
            return Err(StoreError::Tampered {
                name: name.to_owned(),
                version,
            });
        }

        let mut new_meta = list[target_idx].meta.clone();
        new_meta.state = VersionState::Approved;
        new_meta.reviewer = Some(reviewer.to_owned());
        new_meta.reviewed_ms = Some(now_ms);
        new_meta.review_note = note;

        write_meta_atomic(
            &template_dir.join(format!("{version}.meta.json")),
            &new_meta,
        )?;
        list[target_idx].meta = new_meta.clone();

        let prev_idx = list
            .iter()
            .enumerate()
            .find(|(idx, s)| *idx != target_idx && s.meta.state == VersionState::Approved)
            .map(|(idx, _)| idx);

        let superseded = if let Some(idx) = prev_idx {
            let mut prev_meta = list[idx].meta.clone();
            prev_meta.state = VersionState::Superseded;
            let prev_version = prev_meta.version;
            // The approval is already on disk and wins on reload (the newest
            // approved version prints), so a failure here must not report
            // the approval as failed.
            if let Err(e) = write_meta_atomic(
                &template_dir.join(format!("{prev_version}.meta.json")),
                &prev_meta,
            ) {
                tracing::error!(
                    template = name,
                    version = prev_version,
                    "could not mark the previous version superseded; it will be on restart: {e}"
                );
            }
            list[idx].meta = prev_meta;
            Some(prev_version)
        } else {
            None
        };

        Ok((new_meta, superseded))
    }

    /// Rejects or withdraws a draft version.
    pub fn reject(
        &self,
        name: &str,
        version: u32,
        reviewer: &str,
        note: Option<String>,
        now_ms: u64,
    ) -> Result<VersionMeta, StoreError> {
        let mut guard = self.lock();

        let list = guard.get_mut(name).ok_or_else(|| StoreError::NotFound {
            name: name.to_owned(),
            version: Some(version),
        })?;
        let target_idx = list
            .iter()
            .position(|s| s.meta.version == version)
            .ok_or_else(|| StoreError::NotFound {
                name: name.to_owned(),
                version: Some(version),
            })?;

        let current_state = list[target_idx].meta.state;
        if current_state != VersionState::Draft {
            return Err(StoreError::NotDraft {
                version,
                state: current_state,
            });
        }

        let mut new_meta = list[target_idx].meta.clone();
        new_meta.state = VersionState::Rejected;
        new_meta.reviewer = Some(reviewer.to_owned());
        new_meta.reviewed_ms = Some(now_ms);
        new_meta.review_note = note;

        let meta_path = self.dir.join(name).join(format!("{version}.meta.json"));
        write_meta_atomic(&meta_path, &new_meta)?;
        list[target_idx].meta = new_meta.clone();

        Ok(new_meta)
    }

    fn lock(&self) -> MutexGuard<'_, BTreeMap<String, Vec<Stored>>> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

use crate::fsutil::write_atomic;

fn write_meta_atomic(target: &Path, meta: &VersionMeta) -> io::Result<()> {
    let bytes = serde_json::to_vec_pretty(meta).map_err(io::Error::other)?;
    write_atomic(target, &bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    const VALID_JSON: &str = r#"{"name":"t","width_mm":50,"height_mm":25,"fields":[{"name":"sku"}],"elements":[{"type":"text","x_mm":2,"y_mm":2,"height_mm":3,"content":"{{sku}}"}]}"#;
    const VALID_JSON_V2: &str = r#"{"name":"t","width_mm":60,"height_mm":25,"fields":[{"name":"sku"}],"elements":[{"type":"text","x_mm":2,"y_mm":2,"height_mm":3,"content":"{{sku}}"}]}"#;
    const INVALID_FIELD_JSON: &str = r#"{"name":"t","width_mm":50,"height_mm":25,"fields":[{"name":"sku"}],"elements":[{"type":"text","x_mm":2,"y_mm":2,"height_mm":3,"content":"{{nope}}"}]}"#;

    static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new(label: &str) -> Self {
            let id = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos());
            let path = std::env::temp_dir().join(format!(
                "anoomark-store-test-{label}-{}-{id}-{nanos}",
                std::process::id()
            ));
            fs::create_dir_all(&path).expect("create temp dir");
            Self { path }
        }

        fn path(&self) -> &Path {
            &self.path
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    #[test]
    fn draft_and_approve_by_another_user() {
        let dir = TempDir::new("approve");
        let store = TemplateStore::open(dir.path()).expect("open store");

        let draft = store
            .create_draft(
                "shipping",
                VALID_JSON,
                "alice",
                Some("initial".to_owned()),
                1_000,
            )
            .expect("create draft");
        assert_eq!(draft.version, 1);
        assert_eq!(draft.state, VersionState::Draft);
        assert_eq!(draft.author, "alice");
        assert_eq!(draft.created_ms, 1_000);
        assert_eq!(draft.note.as_deref(), Some("initial"));
        assert!(store.approved("shipping").is_none());

        let (approved_meta, superseded) = store
            .approve("shipping", 1, "bob", Some("lgtm".to_owned()), 2_000)
            .expect("approve draft");
        assert_eq!(superseded, None);
        assert_eq!(approved_meta.state, VersionState::Approved);
        assert_eq!(approved_meta.reviewer.as_deref(), Some("bob"));
        assert_eq!(approved_meta.reviewed_ms, Some(2_000));
        assert_eq!(approved_meta.review_note.as_deref(), Some("lgtm"));

        let active = store.approved("shipping").expect("approved template");
        assert_eq!(active.version, 1);
        assert_eq!(active.sha256, approved_meta.sha256);

        let (fetched_meta, fetched_json) = store.get("shipping", 1).expect("get v1");
        assert_eq!(fetched_meta, approved_meta);
        assert_eq!(fetched_json, VALID_JSON);
    }

    #[test]
    fn self_approval_is_refused() {
        let dir = TempDir::new("self-approve");
        let store = TemplateStore::open(dir.path()).expect("open store");

        store
            .create_draft("shipping", VALID_JSON, "alice", None, 1_000)
            .expect("create draft");

        let err = store
            .approve("shipping", 1, "alice", None, 2_000)
            .expect_err("self-approval must fail");
        assert!(matches!(err, StoreError::SelfApproval));
        assert!(store.approved("shipping").is_none());
    }

    #[test]
    fn approving_v2_supersedes_v1() {
        let dir = TempDir::new("supersede");
        let store = TemplateStore::open(dir.path()).expect("open store");

        store
            .create_draft("shipping", VALID_JSON, "alice", None, 1_000)
            .expect("draft v1");
        store
            .approve("shipping", 1, "bob", None, 2_000)
            .expect("approve v1");

        let v2 = store
            .create_draft("shipping", VALID_JSON_V2, "alice", None, 3_000)
            .expect("draft v2");
        assert_eq!(v2.version, 2);

        let (v2_approved, superseded) = store
            .approve("shipping", 2, "carol", None, 4_000)
            .expect("approve v2");
        assert_eq!(superseded, Some(1));
        assert_eq!(v2_approved.state, VersionState::Approved);

        let versions = store.versions("shipping").expect("versions");
        assert_eq!(versions.len(), 2);
        assert_eq!(versions[0].version, 1);
        assert_eq!(versions[0].state, VersionState::Superseded);
        assert_eq!(versions[1].version, 2);
        assert_eq!(versions[1].state, VersionState::Approved);

        let active = store.approved("shipping").expect("active approved");
        assert_eq!(active.version, 2);
    }

    #[test]
    fn reject_draft_including_by_author() {
        let dir = TempDir::new("reject");
        let store = TemplateStore::open(dir.path()).expect("open store");

        store
            .create_draft("shipping", VALID_JSON, "alice", None, 1_000)
            .expect("draft v1");
        let rejected = store
            .reject("shipping", 1, "alice", Some("withdrawn".to_owned()), 1_500)
            .expect("author may reject own draft");

        assert_eq!(rejected.state, VersionState::Rejected);
        assert_eq!(rejected.reviewer.as_deref(), Some("alice"));
        assert_eq!(rejected.reviewed_ms, Some(1_500));
        assert_eq!(rejected.review_note.as_deref(), Some("withdrawn"));
        assert!(store.approved("shipping").is_none());
    }

    #[test]
    fn approve_non_draft_is_refused() {
        let dir = TempDir::new("non-draft");
        let store = TemplateStore::open(dir.path()).expect("open store");

        store
            .create_draft("shipping", VALID_JSON, "alice", None, 1_000)
            .expect("draft v1");
        store
            .approve("shipping", 1, "bob", None, 2_000)
            .expect("approve v1");

        let err = store
            .approve("shipping", 1, "carol", None, 3_000)
            .expect_err("approving already-approved version must fail");
        assert!(matches!(
            err,
            StoreError::NotDraft {
                version: 1,
                state: VersionState::Approved
            }
        ));

        store
            .create_draft("shipping", VALID_JSON, "alice", None, 4_000)
            .expect("draft v2");
        store
            .reject("shipping", 2, "bob", None, 5_000)
            .expect("reject v2");

        let err = store
            .approve("shipping", 2, "carol", None, 6_000)
            .expect_err("approving rejected version must fail");
        assert!(matches!(
            err,
            StoreError::NotDraft {
                version: 2,
                state: VersionState::Rejected
            }
        ));
    }

    #[test]
    fn invalid_json_is_refused() {
        let dir = TempDir::new("invalid-json");
        let store = TemplateStore::open(dir.path()).expect("open store");

        let err = store
            .create_draft("shipping", "{not json", "alice", None, 1_000)
            .expect_err("malformed json must fail");
        assert!(matches!(err, StoreError::Invalid(_)));

        let err = store
            .create_draft("shipping", INVALID_FIELD_JSON, "alice", None, 1_000)
            .expect_err("undeclared field must fail validation");
        assert!(matches!(err, StoreError::Invalid(_)));

        assert!(store.names().is_empty());
    }

    #[test]
    fn bad_names_are_refused() {
        let dir = TempDir::new("bad-names");
        let store = TemplateStore::open(dir.path()).expect("open store");

        let long_name = "a".repeat(65);
        for bad in ["", "../x", ".hidden", "a/b", long_name.as_str()] {
            assert!(!valid_name(bad), "expected `{bad}` to be invalid");
            let err = store
                .create_draft(bad, VALID_JSON, "alice", None, 1_000)
                .expect_err("bad name must be rejected");
            assert!(matches!(err, StoreError::InvalidName(_)));
        }

        let max_valid = "a".repeat(64);
        assert!(valid_name(&max_valid));
        assert!(valid_name("label-01_v2.3"));
    }

    #[test]
    fn reopen_restores_all_state() {
        let dir = TempDir::new("reopen");
        {
            let store = TemplateStore::open(dir.path()).expect("open store");
            store
                .create_draft("alpha", VALID_JSON, "alice", Some("v1".to_owned()), 1_000)
                .expect("alpha v1");
            store
                .approve("alpha", 1, "bob", None, 2_000)
                .expect("approve alpha v1");
            store
                .create_draft("alpha", VALID_JSON_V2, "alice", None, 3_000)
                .expect("alpha v2");
            store
                .approve("alpha", 2, "carol", Some("ok".to_owned()), 4_000)
                .expect("approve alpha v2");
            store
                .create_draft("beta", VALID_JSON, "bob", None, 5_000)
                .expect("beta v1");
            store
                .reject("beta", 1, "alice", Some("no".to_owned()), 6_000)
                .expect("reject beta v1");
        }

        let reopened = TemplateStore::open(dir.path()).expect("reopen store");
        assert_eq!(
            reopened.names(),
            vec!["alpha".to_owned(), "beta".to_owned()]
        );

        let alpha_versions = reopened.versions("alpha").expect("alpha versions");
        assert_eq!(alpha_versions.len(), 2);
        assert_eq!(alpha_versions[0].state, VersionState::Superseded);
        assert_eq!(alpha_versions[1].state, VersionState::Approved);
        assert_eq!(alpha_versions[1].review_note.as_deref(), Some("ok"));

        let active = reopened.approved("alpha").expect("approved alpha");
        assert_eq!(active.version, 2);

        let (_, json) = reopened.get("alpha", 2).expect("get alpha v2");
        assert_eq!(json, VALID_JSON_V2);

        let beta_versions = reopened.versions("beta").expect("beta versions");
        assert_eq!(beta_versions.len(), 1);
        assert_eq!(beta_versions[0].state, VersionState::Rejected);
        assert!(reopened.approved("beta").is_none());
    }

    #[test]
    fn tampering_with_json_makes_open_fail() {
        let dir = TempDir::new("tampered");
        {
            let store = TemplateStore::open(dir.path()).expect("open store");
            store
                .create_draft("shipping", VALID_JSON, "alice", None, 1_000)
                .expect("draft v1");
        }

        let json_path = dir.path().join("shipping").join("1.json");
        fs::write(&json_path, VALID_JSON_V2).expect("tamper with 1.json");

        let err = TemplateStore::open(dir.path()).expect_err("open must detect tampering");
        assert!(matches!(
            err,
            StoreError::Tampered { ref name, version: 1 } if name == "shipping"
        ));
    }
    // Maintainer tests.

    #[test]
    fn names_that_alias_on_windows_or_macos_are_refused() {
        for n in [
            "Bin", "bin.", "con", "nul.json", "com1", "lpt9", "-x", "_x", "a b", r"a\b", "a/b",
        ] {
            assert!(!valid_name(n), "{n}");
        }
        for n in [
            "bin",
            "pallet-sscc",
            "udi_v2.1",
            "9x",
            "console",
            "com10",
            "a",
        ] {
            assert!(valid_name(n), "{n}");
        }
    }

    #[test]
    fn an_older_draft_cannot_roll_back_the_approved_version() {
        let dir = TempDir::new("stale");
        let store = TemplateStore::open(dir.path()).unwrap();
        store.create_draft("bin", VALID_JSON, "a", None, 1).unwrap();
        store
            .create_draft("bin", VALID_JSON_V2, "a", None, 2)
            .unwrap();
        store.approve("bin", 2, "b", None, 3).unwrap();
        assert!(matches!(
            store.approve("bin", 1, "b", None, 4),
            Err(StoreError::Stale {
                version: 1,
                approved: 2
            })
        ));
        assert_eq!(store.approved("bin").unwrap().version, 2);
    }

    #[test]
    fn two_approved_versions_after_a_crash_resolve_to_the_newest() {
        let dir = TempDir::new("crash");
        {
            let store = TemplateStore::open(dir.path()).unwrap();
            store.create_draft("bin", VALID_JSON, "a", None, 1).unwrap();
            store.approve("bin", 1, "b", None, 2).unwrap();
            store
                .create_draft("bin", VALID_JSON_V2, "a", None, 3)
                .unwrap();
        }
        // Simulate a crash after v2's meta was written as approved but before v1 was superseded.
        let p = dir.path().join("bin").join("2.meta.json");
        let meta = fs::read_to_string(&p)
            .unwrap()
            .replace("\"draft\"", "\"approved\"");
        fs::write(&p, meta).unwrap();
        let store = TemplateStore::open(dir.path()).unwrap();
        assert_eq!(store.approved("bin").unwrap().version, 2);
        let states: Vec<_> = store
            .versions("bin")
            .unwrap()
            .iter()
            .map(|m| m.state)
            .collect();
        assert_eq!(states, [VersionState::Superseded, VersionState::Approved]);
    }

    #[test]
    fn a_stray_version_file_is_never_overwritten() {
        let dir = TempDir::new("stray");
        let store = TemplateStore::open(dir.path()).unwrap();
        fs::create_dir_all(dir.path().join("bin")).unwrap();
        fs::write(dir.path().join("bin").join("1.meta.json"), "{}").unwrap();
        assert!(matches!(
            store.create_draft("bin", VALID_JSON, "a", None, 1),
            Err(StoreError::Io(_))
        ));
    }
}

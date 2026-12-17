// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2026 ANOO Intelligence, LLC

//! API users and roles.
//!
//! Each user has a token; the agent keeps only its SHA-256, so the config
//! file holds no secrets. Roles decide what a user may do:
//!
//! | Role | May |
//! |---|---|
//! | `print` | submit print jobs (API and D365 connector) |
//! | `edit` | create template drafts |
//! | `approve` | approve or reject drafts written by someone else |
//! | `audit` | read and verify the audit log |
//! | `replicate` | send job copies and heartbeats to a failover standby (for the primary agent's token) |
//! | `admin` | everything |
//!
//! Every user may read printers, jobs and templates.

use serde::{Deserialize, Serialize};

use crate::audit::sha256_hex;

/// What a user may do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// Submit print jobs.
    Print,
    /// Create template drafts.
    Edit,
    /// Approve or reject template drafts.
    Approve,
    /// Read and verify the audit log.
    Audit,
    /// Replicate jobs to this agent as a failover standby.
    Replicate,
    /// Everything.
    Admin,
}

/// A user, as configured in `[[users]]`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UserConfig {
    /// Name recorded in the audit log and on approvals.
    pub name: String,
    /// Roles.
    pub roles: Vec<Role>,
    /// Lowercase hex SHA-256 of the user's token
    /// (`anoomark-agent new-token` prints a token and its hash).
    pub token_sha256: String,
}

/// The user making a request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct User {
    /// Name.
    pub name: String,
    /// Roles.
    pub roles: Vec<Role>,
}

impl User {
    /// Whether the user has `role` (admins have every role).
    pub fn can(&self, role: Role) -> bool {
        self.roles.iter().any(|r| *r == role || *r == Role::Admin)
    }
}

/// Name of the user that the single shared secret authenticates as.
pub const SHARED_SECRET_USER: &str = "api";
/// Name of the user for unauthenticated requests on loopback.
pub const LOCAL_USER: &str = "local";

/// How the agent authenticates requests.
#[derive(Debug, Clone)]
pub struct Users {
    users: Vec<(User, [u8; 32])>,
    /// Neither users nor a secret: loopback-only development mode.
    open: bool,
}

/// Parse 64 hex digits.
fn parse_hash(hex: &str) -> Option<[u8; 32]> {
    let hex = hex.trim();
    if hex.len() != 64 || !hex.is_ascii() {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(out)
}

fn hash(token: &str) -> [u8; 32] {
    parse_hash(&sha256_hex(token.as_bytes())).unwrap_or([0; 32])
}

/// Compare without an early exit, so timing does not reveal how much matched.
fn ct_eq(a: &[u8; 32], b: &[u8; 32]) -> bool {
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

impl Users {
    /// Build from the configured users and the optional shared secret.
    /// The shared secret, if set, authenticates as user `api` with every
    /// role, as before users existed.
    pub fn new(configured: &[UserConfig], secret: Option<&str>) -> anyhow::Result<Self> {
        let mut users = Vec::new();
        let mut names = std::collections::HashSet::new();
        for u in configured {
            anyhow::ensure!(
                !u.name.trim().is_empty() && u.name.len() <= 64,
                "user name must be 1 to 64 characters"
            );
            anyhow::ensure!(
                names.insert(u.name.clone()),
                "duplicate user name `{}`",
                u.name
            );
            anyhow::ensure!(!u.roles.is_empty(), "user `{}` has no roles", u.name);
            let h = parse_hash(&u.token_sha256.to_ascii_lowercase()).ok_or_else(|| {
                anyhow::anyhow!(
                    "user `{}`: token_sha256 must be 64 hex digits (see `anoomark-agent new-token`)",
                    u.name
                )
            })?;
            anyhow::ensure!(
                !users.iter().any(|(_, other)| other == &h),
                "user `{}` has the same token as another user",
                u.name
            );
            users.push((
                User {
                    name: u.name.clone(),
                    roles: u.roles.clone(),
                },
                h,
            ));
        }
        if let Some(s) = secret {
            anyhow::ensure!(
                !names.contains(SHARED_SECRET_USER),
                "user name `{SHARED_SECRET_USER}` is reserved for the shared API secret"
            );
            users.push((
                User {
                    name: SHARED_SECRET_USER.into(),
                    roles: vec![Role::Admin],
                },
                hash(s),
            ));
        }
        Ok(Self {
            open: users.is_empty(),
            users,
        })
    }

    /// Whether any credential is configured. Without one the agent only
    /// listens on loopback and treats every request as user `local`.
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Number of configured users, the shared secret included.
    pub fn len(&self) -> usize {
        self.users.len()
    }

    /// Whether no users are configured.
    pub fn is_empty(&self) -> bool {
        self.users.is_empty()
    }

    /// The user a bearer token belongs to.
    pub fn authenticate(&self, token: Option<&str>) -> Option<User> {
        if self.open {
            return Some(User {
                name: LOCAL_USER.into(),
                roles: vec![Role::Admin],
            });
        }
        let h = hash(token?.trim());
        let mut found = None;
        // Check every user, so timing does not reveal which one matched.
        for (u, uh) in &self.users {
            if ct_eq(&h, uh) && found.is_none() {
                found = Some(u.clone());
            }
        }
        found
    }
}

/// A new random token (244 random bits from the OS) and its SHA-256.
pub fn new_token() -> (String, String) {
    let token = format!(
        "am_{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    );
    let h = sha256_hex(token.as_bytes());
    (token, h)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(name: &str, roles: &[Role], token: &str) -> UserConfig {
        UserConfig {
            name: name.into(),
            roles: roles.to_vec(),
            token_sha256: sha256_hex(token.as_bytes()),
        }
    }

    #[test]
    fn tokens_map_to_users() {
        let u = Users::new(
            &[
                cfg("priya", &[Role::Edit], "t-priya"),
                cfg("sam", &[Role::Approve, Role::Print], "t-sam"),
            ],
            Some("shared"),
        )
        .unwrap();
        assert!(!u.is_open());
        assert_eq!(u.authenticate(Some("t-priya")).unwrap().name, "priya");
        let sam = u.authenticate(Some(" t-sam ")).unwrap();
        assert!(sam.can(Role::Approve) && sam.can(Role::Print) && !sam.can(Role::Edit));
        let api = u.authenticate(Some("shared")).unwrap();
        assert_eq!(api.name, SHARED_SECRET_USER);
        assert!(api.can(Role::Audit));
        assert!(u.authenticate(Some("nope")).is_none());
        assert!(u.authenticate(None).is_none());
        assert!(u.authenticate(Some("")).is_none());
    }

    #[test]
    fn open_mode_only_without_credentials() {
        let u = Users::new(&[], None).unwrap();
        assert!(u.is_open());
        assert_eq!(u.authenticate(None).unwrap().name, LOCAL_USER);
    }

    #[test]
    fn bad_config_is_refused() {
        let mut bad = cfg("x", &[Role::Edit], "t");
        bad.token_sha256 = "abc".into();
        assert!(Users::new(&[bad], None).is_err());
        assert!(Users::new(&[cfg("x", &[], "t")], None).is_err());
        assert!(Users::new(
            &[cfg("x", &[Role::Edit], "t"), cfg("x", &[Role::Edit], "u")],
            None
        )
        .is_err());
        assert!(Users::new(
            &[cfg("x", &[Role::Edit], "t"), cfg("y", &[Role::Edit], "t")],
            None
        )
        .is_err());
        assert!(Users::new(&[cfg("api", &[Role::Edit], "t")], Some("s")).is_err());
        // Upper-case hex is fine.
        let mut upper = cfg("x", &[Role::Edit], "t");
        upper.token_sha256 = upper.token_sha256.to_uppercase();
        assert!(Users::new(&[upper], None)
            .unwrap()
            .authenticate(Some("t"))
            .is_some());
    }

    #[test]
    fn new_tokens_are_unique_and_hash_back() {
        let (a, ha) = new_token();
        let (b, _) = new_token();
        assert_ne!(a, b);
        assert_eq!(a.len(), 67);
        assert_eq!(sha256_hex(a.as_bytes()), ha);
    }
}

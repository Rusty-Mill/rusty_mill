//! A route's revoked-token list: `lelPolicy.revoked` (Let Em Loose #1382
//! slice 3, D249, D250).
//!
//! orch appends one JSON line per ended session, `{"jti":"<hex>","exp":<unix
//! secs>}`. A token whose `jti` is listed is refused, whatever its `exp`.
//!
//! # Fails closed
//!
//! A list that is missing or unreadable at startup, or that has a malformed
//! line, stops the gateway ([`RevokedList::load`]). One that later turns
//! missing, unreadable or malformed refuses every token on the route until
//! it reads cleanly again: a broken list must not quietly let a revoked
//! token back in. A token with no `jti` is refused too, since it could never
//! be revoked.
//!
//! # Ending sessions
//!
//! A revoked token's MCP sessions must end as well, or its per-session
//! upstreams would live on until they went idle. The list remembers the
//! claims of every token it let through, by `jti`; [`RevokedList::reload`]
//! hands back those that are now listed, so the caller can revoke them in its
//! MCP handler (`HttpHandler::revoke`): their sessions end and they can open
//! no more. Remembered claims are dropped once the token expires.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::SystemTime;

use http::StatusCode;
use rusty_json::Value;

use crate::AuthRejection;

/// A revoked-token list that cannot be loaded at startup.
#[derive(Debug, thiserror::Error)]
#[error("revoked-token list `{path}`: {reason}")]
pub struct RevokedError {
    /// The file.
    pub path: String,
    /// What is wrong with it.
    pub reason: String,
}

/// What a file looked like when it was last read: its modification time and
/// length. orch only appends, so each revocation changes both.
type Stamp = (Option<SystemTime>, u64);

/// The listed `jti`s, or why the file could not be read.
type Listed = Result<BTreeSet<String>, String>;

/// A token let through, remembered so its sessions can be ended if it is
/// revoked later.
#[derive(Debug)]
struct Seen {
    claims: Value,
    exp: u64,
}

#[derive(Debug)]
struct State {
    stamp: Option<Stamp>,
    listed: Listed,
    seen: HashMap<String, Seen>,
}

/// One route's revoked-token list.
#[derive(Debug)]
pub struct RevokedList {
    path: PathBuf,
    state: Mutex<State>,
}

impl RevokedList {
    /// Read the list at `path`.
    ///
    /// # Errors
    /// The file is missing, unreadable or has a malformed line.
    pub fn load(path: &str) -> Result<Self, RevokedError> {
        let path = PathBuf::from(path);
        let (stamp, listed) = read(&path);
        let listed = listed.map_err(|reason| RevokedError {
            path: path.display().to_string(),
            reason,
        })?;
        Ok(RevokedList {
            path,
            state: Mutex::new(State {
                stamp,
                listed: Ok(listed),
                seen: HashMap::new(),
            }),
        })
    }

    /// Let a verified token through, or refuse it: it has no `jti`, its `jti`
    /// is listed, or the list cannot be read right now.
    ///
    /// # Errors
    /// The refusal to answer with.
    pub fn check(&self, claims: &Value) -> Result<(), AuthRejection> {
        let Some(jti) = claims
            .get("jti")
            .and_then(Value::as_str)
            .filter(|j| !j.is_empty())
        else {
            return Err(unauthorized(
                "the access token has no `jti`, so it cannot be revoked",
            ));
        };
        let mut state = lock(&self.state);
        match &state.listed {
            // Not the caller's fault, and a fresh token would fare no better:
            // a 401 would only send it through a login that fixes nothing.
            Err(_) => {
                return Err(AuthRejection {
                    status: StatusCode::SERVICE_UNAVAILABLE,
                    error: None,
                    description: "the revoked-token list cannot be read".to_owned(),
                });
            }
            Ok(listed) if listed.contains(jti) => {
                return Err(unauthorized("the access token has been revoked"));
            }
            Ok(_) => {}
        }
        let exp = claims
            .get("exp")
            .and_then(Value::as_u64)
            .unwrap_or(u64::MAX);
        state.seen.insert(
            jti.to_owned(),
            Seen {
                claims: claims.clone(),
                exp,
            },
        );
        Ok(())
    }

    /// Re-read the file if it changed since the last read, and hand back the
    /// `jti` and claims of every token let through that is now listed, each
    /// once. Forgets tokens that expired before `now` (Unix seconds).
    ///
    /// Looks for listed tokens on every call, not only when the file changed,
    /// so a token checked just before a reload is still caught by the next.
    pub fn reload(&self, now: u64) -> Vec<(String, Value)> {
        let stamp = stamp(&self.path);
        let mut state = lock(&self.state);
        if stamp.is_none() || stamp != state.stamp || state.listed.is_err() {
            let (stamp, listed) = read(&self.path);
            if let Err(reason) = &listed {
                rusty_log::error!(
                    path = %self.path.display(),
                    %reason,
                    "revoked-token list unreadable; refusing every token on the route"
                );
            }
            state.stamp = stamp;
            state.listed = listed;
        }
        state.seen.retain(|_, seen| seen.exp >= now);
        let State { listed, seen, .. } = &mut *state;
        let Ok(listed) = listed else {
            return Vec::new();
        };
        let revoked: Vec<String> = seen
            .keys()
            .filter(|jti| listed.contains(*jti))
            .cloned()
            .collect();
        revoked
            .into_iter()
            .filter_map(|jti| seen.remove(&jti).map(|s| (jti, s.claims)))
            .collect()
    }
}

/// Parse the list: one JSON object per line with a non-empty string `jti`
/// and a whole-number `exp`. Blank lines are skipped.
///
/// # Errors
/// The first malformed line, by number.
pub fn parse(text: &str) -> Result<BTreeSet<String>, String> {
    let mut listed = BTreeSet::new();
    for (n, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let entry = Value::from_json_str(line).map_err(|e| format!("line {}: {e}", n + 1))?;
        let jti = entry
            .get("jti")
            .and_then(Value::as_str)
            .filter(|j| !j.is_empty())
            .ok_or_else(|| format!("line {}: `jti` must be a non-empty string", n + 1))?;
        if entry.get("exp").and_then(Value::as_u64).is_none() {
            return Err(format!("line {}: `exp` must be a whole number", n + 1));
        }
        listed.insert(jti.to_owned());
    }
    Ok(listed)
}

fn stamp(path: &Path) -> Option<Stamp> {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.modified().ok(), meta.len()))
}

/// The file's stamp, taken before the read so a write during it is seen by
/// the next reload, and its contents.
fn read(path: &Path) -> (Option<Stamp>, Listed) {
    let stamp = stamp(path);
    let listed = std::fs::read(path)
        .map_err(|e| e.to_string())
        .and_then(|bytes| String::from_utf8(bytes).map_err(|_| "not UTF-8".to_owned()))
        .and_then(|text| parse(&text));
    (stamp, listed)
}

fn unauthorized(description: &str) -> AuthRejection {
    AuthRejection::unauthorized("invalid_token", description)
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    // The state stays valid if a holder panicked.
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests;

//! Pairing state for C57 (docs/projects/mux/PAIRING.md): the one file of
//! pending pairing tokens and the principals they admitted.
//!
//! A *pending* line keeps a token's SHA-256, its name, the tailnet principal
//! it is for and when it expires. A *paired* line keeps a principal a
//! redeemed token admitted. Every change is a pure edit of the file's text,
//! so pending and paired never disagree; the caller replaces the file whole.
//! A token is single use: [`State::redeem`] removes its line as it adds the
//! paired one, and a peer other than the one the token names is refused
//! without spending it.
//!
//! ```text
//! pending NAME HASH PRINCIPAL EXPIRES
//! paired PRINCIPAL NAME SINCE
//! ```
//!
//! Times are seconds since the Unix epoch, passed in so the logic has no clock.

use std::collections::BTreeMap;
use std::fmt;

use rusty_crypto_key::constant_time_eq;
use rusty_sha2::{Hash, Sha256};

use crate::token::{LEN, check_name};

pub use file::{Lock, save, sync};

mod file;

/// A token's lifetime when none is asked for, in seconds.
pub const DEFAULT_TTL: u64 = 300;
/// The longest token lifetime, in seconds.
pub const MAX_TTL: u64 = 3600;
/// The longest principal.
const MAX_PRINCIPAL: usize = 256;

/// A pairing token not yet redeemed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pending {
    /// The principal the token admits, `ts:LOGIN` or `ts-node:NAME`.
    pub principal: String,
    /// When the token stops working, in seconds since the epoch.
    pub expires: u64,
    hash: [u8; 32],
}

/// A principal a token admitted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paired {
    /// The name of the pairing that admitted it.
    pub name: String,
    /// When it was admitted, in seconds since the epoch.
    pub since: u64,
}

/// Why [`State::redeem`] refused a token.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// No pending token is this one (never made, spent, or purged).
    Unknown,
    /// The token's lifetime is over.
    Expired,
    /// The token names another principal; it stays usable by that one.
    WrongPeer,
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Unknown => "no such pairing token",
            Self::Expired => "the pairing token has expired",
            Self::WrongPeer => "the pairing token is for another peer",
        })
    }
}

impl std::error::Error for Refused {}

/// The pending tokens and paired principals a pairing file holds.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct State {
    pending: BTreeMap<String, Pending>,
    paired: BTreeMap<String, Paired>,
}

fn hash(token: &[u8]) -> [u8; 32] {
    let mut sha = Sha256::new();
    sha.update(token);
    sha.finalize()
}

/// Whether `principal` is `ts:LOGIN` or `ts-node:NAME`, one word.
pub fn check_principal(principal: &str) -> Result<(), String> {
    let name = principal
        .strip_prefix("ts:")
        .or_else(|| principal.strip_prefix("ts-node:"));
    let ok = principal.len() <= MAX_PRINCIPAL
        && name.is_some_and(|n| {
            !n.is_empty() && n.chars().all(|c| !c.is_whitespace() && !c.is_control())
        });
    if ok {
        return Ok(());
    }
    Err(format!(
        "{principal:?} is not a tailnet principal (`ts:LOGIN` or `ts-node:NAME`)"
    ))
}

impl State {
    /// The state `text` holds. A bad line, name, hash or principal, or a
    /// name or principal listed twice, refuses the whole file.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut state = Self::default();
        for (n, line) in text.lines().enumerate() {
            let at = |why: String| format!("line {}: {why}", n + 1);
            let words: Vec<&str> = line.split_whitespace().collect();
            let number = |s: &str| {
                s.parse::<u64>()
                    .map_err(|_| at(format!("{s:?} is not a time")))
            };
            match words[..] {
                [] => {}
                ["pending", name, digest, principal, expires] => {
                    check_name(name).map_err(&at)?;
                    check_principal(principal).map_err(&at)?;
                    let hash = rusty_hex::decode_array::<32>(digest)
                        .map_err(|_| at(format!("the hash of {name} is not 64 hex digits")))?;
                    let pending = Pending { principal: principal.to_owned(), expires: number(expires)?, hash };
                    if state.pending.insert(name.to_owned(), pending).is_some() {
                        return Err(at(format!("{name} is pending already")));
                    }
                }
                ["paired", principal, name, since] => {
                    check_principal(principal).map_err(&at)?;
                    check_name(name).map_err(&at)?;
                    let paired = Paired { name: name.to_owned(), since: number(since)? };
                    if state.paired.insert(principal.to_owned(), paired).is_some() {
                        return Err(at(format!("{principal} is paired already")));
                    }
                }
                _ => return Err(at("expected `pending NAME HASH PRINCIPAL EXPIRES` or `paired PRINCIPAL NAME SINCE`".into())),
            }
        }
        Ok(state)
    }

    /// The file's text.
    pub fn text(&self) -> String {
        let pending = self.pending.iter().map(|(name, p)| {
            format!(
                "pending {name} {} {} {}\n",
                rusty_hex::encode(&p.hash),
                p.principal,
                p.expires
            )
        });
        let paired = self
            .paired
            .iter()
            .map(|(who, p)| format!("paired {who} {} {}\n", p.name, p.since));
        pending.chain(paired).collect()
    }

    /// Adds a pending token `name`, made of `bytes`, for `principal`, living
    /// `ttl` seconds from `now`; returns when it expires. A name pending, a
    /// principal already paired, or a `ttl` of 0 or over [`MAX_TTL`] is refused.
    pub fn add(
        &mut self,
        name: &str,
        bytes: &[u8; LEN],
        principal: &str,
        now: u64,
        ttl: u64,
    ) -> Result<u64, String> {
        check_name(name)?;
        check_principal(principal)?;
        if ttl == 0 || ttl > MAX_TTL {
            return Err(format!(
                "a pairing token lives 1 to {MAX_TTL} seconds, not {ttl}"
            ));
        }
        if self.pending.contains_key(name) {
            return Err(format!(
                "pairing {name} is pending; `pair revoke {name}` first"
            ));
        }
        if self.paired.contains_key(principal) {
            return Err(format!("{principal} is paired already"));
        }
        let expires = now.saturating_add(ttl);
        let pending = Pending {
            principal: principal.to_owned(),
            expires,
            hash: hash(bytes),
        };
        self.pending.insert(name.to_owned(), pending);
        Ok(expires)
    }

    /// Redeems `presented` for `peer`: the token must be pending, live and
    /// for `peer`. On success its line is replaced by a paired one and the
    /// pairing's name is returned. Every line is compared in constant time.
    /// A refusal changes nothing, so a wrong peer does not spend the token.
    pub fn redeem(&mut self, presented: &[u8], peer: &str, now: u64) -> Result<String, Refused> {
        let digest = hash(presented);
        let mut found = None;
        for (name, p) in &self.pending {
            if constant_time_eq(&p.hash, &digest) {
                found = Some(name.clone());
            }
        }
        let name = found.ok_or(Refused::Unknown)?;
        let p = &self.pending[&name];
        if now >= p.expires {
            return Err(Refused::Expired);
        }
        if p.principal != peer {
            return Err(Refused::WrongPeer);
        }
        self.pending.remove(&name);
        self.paired.insert(
            peer.to_owned(),
            Paired {
                name: name.clone(),
                since: now,
            },
        );
        Ok(name)
    }

    /// Drops the tokens expired at `now`; returns how many.
    pub fn purge(&mut self, now: u64) -> usize {
        let before = self.pending.len();
        self.pending.retain(|_, p| now < p.expires);
        before - self.pending.len()
    }

    /// Removes the pending token `name`, which must exist.
    pub fn revoke_pending(&mut self, name: &str) -> Result<(), String> {
        self.pending
            .remove(name)
            .map(|_| ())
            .ok_or_else(|| format!("no pending pairing {name}"))
    }

    /// Removes the paired principal `principal`, which must exist.
    pub fn revoke_paired(&mut self, principal: &str) -> Result<(), String> {
        self.paired
            .remove(principal)
            .map(|_| ())
            .ok_or_else(|| format!("{principal} is not paired"))
    }

    /// The pending tokens by name.
    pub fn pending(&self) -> impl Iterator<Item = (&str, &Pending)> {
        self.pending.iter().map(|(name, p)| (name.as_str(), p))
    }

    /// The paired principals.
    pub fn paired(&self) -> impl Iterator<Item = (&str, &Paired)> {
        self.paired.iter().map(|(who, p)| (who.as_str(), p))
    }
}

#[cfg(test)]
mod tests;

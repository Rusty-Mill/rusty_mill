//! Pairing on the server (C57, docs/projects/mux/PAIRING.md): an unlisted
//! tailnet peer that sends a live pairing token as its first 32 bytes is
//! admitted, and its principal is kept in the pairing file from then on.
//!
//! The file is `rusty_mux_script::pairing::State`; `rusty-mux-ctl pair` makes
//! the pending tokens. Redemption is one serialized, durable replace: under
//! `FILE.lock`, verify token, expiry and the principal the peer is, build the
//! new state, write it (temp, sync, rename, directory sync), and only then
//! admit. A failed write leaves the state *unconfirmed*: nothing is redeemed
//! or reloaded until the file and directory sync, and the file is then
//! adopted as it stands. All file work runs on a thread of its own, so a
//! slow disk stalls only pairing.

use std::cell::RefCell;
use std::collections::HashMap;
use std::io;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use rusty_mux_script::pairing::{self, Lock, Refused, State};

use crate::login::read_identified;

/// Bad tokens a source may send before it is held.
const BAD_TOKENS: u8 = 3;
/// How long a held source is refused.
const HOLD: Duration = Duration::from_secs(300);
/// Sources remembered; past this, an unknown source is held (fail closed).
const MAX_SOURCES: usize = 1024;

/// Why a peer was not admitted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Denied {
    /// The source sent too many bad tokens lately.
    Held,
    /// Another redemption or edit is in progress; nothing was spent.
    Busy,
    /// The file is not known to be durable, so nothing is redeemed.
    Unconfirmed,
    /// The token did not redeem.
    Token(Refused),
}

impl Denied {
    /// Whether the refusal counts against the source.
    fn bad(self) -> bool {
        matches!(self, Self::Token(_))
    }
}

impl std::fmt::Display for Denied {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Held => f.write_str("source held after bad tokens"),
            Self::Busy => f.write_str("pairing file busy"),
            Self::Unconfirmed => f.write_str("pairing file not confirmed durable"),
            Self::Token(r) => r.fmt(f),
        }
    }
}

/// How a critical section failed.
enum Failure {
    Locked,
    Token(Refused),
    Io(io::Error),
}

/// The pairing file in force.
pub(crate) struct Pairing {
    file: PathBuf,
    inner: RefCell<Inner>,
    holds: RefCell<Holds>,
    /// Where a test makes the next write fail.
    #[cfg(test)]
    inject: std::sync::Arc<std::sync::atomic::AtomicU8>,
}

struct Inner {
    state: State,
    unconfirmed: bool,
    busy: bool,
}

/// Runs `f` on a thread of its own and waits for it.
async fn off<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> io::Result<T> {
    let (tx, rx) = rusty_tokio::sync::oneshot::channel();
    std::thread::Builder::new()
        .name("rusty-mux-pairing".into())
        .spawn(move || {
            let _ = tx.send(f());
        })?;
    rx.await
        .map_err(|_| io::Error::other("the pairing worker stopped"))
}

/// The state in `file`, checked as the allowlist is; a missing file is empty.
fn read_state(file: &Path) -> io::Result<(State, Option<crate::FileId>)> {
    let (text, id) = match read_identified(file, "pairing file") {
        Ok((text, id)) => (text, Some(id)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => (String::new(), None),
        Err(e) => return Err(e),
    };
    let state = State::parse(&text).map_err(|e| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{}: {e}", file.display()),
        )
    })?;
    Ok((state, id))
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

impl Pairing {
    /// Opens `file`: syncs it and its directory, then reads it, so a state
    /// that reached the disk cache but not the disk is never trusted.
    pub(crate) async fn open(file: PathBuf) -> io::Result<(Self, Option<crate::FileId>)> {
        let path = file.clone();
        let (state, id) = off(move || {
            pairing::sync(&path)?;
            read_state(&path)
        })
        .await??;
        let pairing = Self {
            file,
            inner: RefCell::new(Inner {
                state,
                unconfirmed: false,
                busy: false,
            }),
            holds: RefCell::default(),
            #[cfg(test)]
            inject: Default::default(),
        };
        Ok((pairing, id))
    }

    /// The paired principals, as the allowlist names them.
    pub(crate) fn paired(&self) -> Vec<String> {
        self.inner
            .borrow()
            .state
            .paired()
            .map(|(id, _)| id.to_owned())
            .collect()
    }

    /// Redeems `token`, sent by `peer` (a principal id) from `source`.
    pub(crate) async fn redeem(
        &self,
        source: IpAddr,
        token: [u8; 32],
        peer: String,
    ) -> Result<(), Denied> {
        if self.holds.borrow().held(source, Instant::now()) {
            return Err(Denied::Held);
        }
        #[cfg(test)]
        let inject = self.inject.clone();
        let result = self
            .critical(move |file, mut state| {
                state.purge(now());
                state.redeem(&token, &peer, now()).map_err(Failure::Token)?;
                #[cfg(test)]
                if let Some(err) = injected(&inject, file, &state) {
                    return Err(Failure::Io(err));
                }
                pairing::save(file, &state.text()).map_err(Failure::Io)?;
                Ok(state)
            })
            .await;
        match result {
            Ok(()) => self.holds.borrow_mut().forgive(source),
            Err(denied) if denied.bad() => self.holds.borrow_mut().bad(source, Instant::now()),
            Err(_) => {}
        }
        result
    }

    /// Reads the file again (SIGHUP): the state it shows once it is durable.
    pub(crate) async fn reload(&self) -> io::Result<Option<crate::FileId>> {
        let id = std::sync::Arc::new(std::sync::Mutex::new(None));
        let keep = id.clone();
        self.critical(move |file, _| {
            pairing::sync(file).map_err(Failure::Io)?;
            let (state, id) = read_state(file).map_err(Failure::Io)?;
            *keep
                .lock()
                .map_err(|_| Failure::Io(io::Error::other("poisoned")))? = id;
            Ok(state)
        })
        .await
        .map_err(|d| io::Error::other(d.to_string()))?;
        Ok(id.lock().map_err(|_| io::Error::other("poisoned"))?.take())
    }

    /// One serialized step on the file: takes the busy flag and `FILE.lock`,
    /// first making the file durable and adopting it if the last write
    /// failed, then runs `work` on the state and installs what it returns.
    async fn critical(
        &self,
        work: impl FnOnce(&Path, State) -> Result<State, Failure> + Send + 'static,
    ) -> Result<(), Denied> {
        let redo = {
            let mut inner = self.inner.borrow_mut();
            if inner.busy {
                return Err(Denied::Busy);
            }
            inner.busy = true;
            inner.unconfirmed
        };
        let file = self.file.clone();
        let done = off(move || -> (Option<State>, Result<State, Failure>) {
            let _lock = match Lock::take(&file) {
                Ok(lock) => lock,
                Err(_) => return (None, Err(Failure::Locked)),
            };
            // The file as it is now, under the lock: `ctl` may have edited it
            // since the last step, and a stale snapshot must not replace that.
            let synced =
                if redo { pairing::sync(&file) } else { Ok(()) }.and_then(|()| read_state(&file));
            let base = match synced {
                Ok((state, _)) => state,
                Err(err) => return (None, Err(Failure::Io(err))),
            };
            // `base` is the file as it is; a refusal keeps it.
            let result = work(&file, base.clone());
            (Some(base), result)
        })
        .await;
        let mut inner = self.inner.borrow_mut();
        inner.busy = false;
        let Ok((base, result)) = done else {
            return Err(Denied::Busy);
        };
        match result {
            Ok(state) => {
                inner.state = state;
                inner.unconfirmed = false;
                Ok(())
            }
            Err(Failure::Token(refused)) => {
                // Refused on a file that is durable: adopt it as it stands.
                if let Some(base) = base {
                    inner.state = base;
                    inner.unconfirmed = false;
                }
                Err(Denied::Token(refused))
            }
            Err(Failure::Locked) => Err(Denied::Busy),
            Err(Failure::Io(err)) => {
                eprintln!("rusty-mux-server: pairing: {}: {err}", self.file.display());
                inner.unconfirmed = true;
                Err(Denied::Unconfirmed)
            }
        }
    }
}

/// Bad tokens per source.
#[derive(Default)]
struct Holds(HashMap<IpAddr, (u8, Instant)>);

impl Holds {
    fn held(&self, source: IpAddr, at: Instant) -> bool {
        match self.0.get(&source) {
            Some(&(n, since)) if n >= BAD_TOKENS => at.duration_since(since) < HOLD,
            None => self.0.len() >= MAX_SOURCES,
            Some(_) => false,
        }
    }

    fn bad(&mut self, source: IpAddr, at: Instant) {
        self.0
            .retain(|_, (n, since)| *n < BAD_TOKENS || at.duration_since(*since) < HOLD);
        if let Some(entry) = self.0.get_mut(&source) {
            entry.0 = entry.0.saturating_add(1);
            entry.1 = at;
        } else if self.0.len() < MAX_SOURCES {
            self.0.insert(source, (1, at));
        }
    }

    fn forgive(&mut self, source: IpAddr) {
        self.0.remove(&source);
    }
}

/// Makes the write fail as a test asked: 1, before anything is written; 2,
/// after the file was replaced but before its directory was made durable.
#[cfg(test)]
fn injected(inject: &std::sync::atomic::AtomicU8, file: &Path, state: &State) -> Option<io::Error> {
    use std::sync::atomic::Ordering;
    match inject.swap(0, Ordering::SeqCst) {
        0 => None,
        1 => Some(io::Error::other("injected: before the write")),
        _ => {
            let _ = pairing::save(file, &state.text());
            Some(io::Error::other("injected: directory sync"))
        }
    }
}

#[cfg(test)]
mod tests;

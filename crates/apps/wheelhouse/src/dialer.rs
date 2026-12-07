//! The real [`Dial`](crate::hub::Dial) of the host hub (C58): reach a
//! host the way `rusty-mux-ctl --host` does ([`rusty_mux_client::reach`]),
//! then say Hello on its socket and read its sessions from a List. The
//! connection ends with the answer; switching to one of the sessions makes
//! its own (3c).

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use rusty_mux_client::Conn;
use rusty_mux_client::attach::{self, Requests};
use rusty_mux_client::reach::{self, Files, Kind};
use rusty_mux_client::stop::Stop;
use rusty_mux_core::{BlockId, ClientId, SessionId, WindowId};
use rusty_mux_proto::{Entry, Features, Message};

use crate::hub::{Dial, Fail, Listed, PATIENCE};

/// What the hub asks a host for: checkpoints (the client insists), the
/// right to List, the layout (which windows have blocks), and who is
/// attached.
const LIST: Features = Features::CHECKPOINT_V6
    .union(Features::INSPECT)
    .union(Features::LAYOUT)
    .union(Features::LABELS)
    .union(Features::SESSION_NAMES);

/// Where hosts are looked up: the hosts file, the config and `ssh`.
#[derive(Clone, Debug, Default)]
pub struct Dialer {
    pub hosts: Option<PathBuf>,
    pub config: Option<PathBuf>,
    pub ssh: Option<OsString>,
}

impl Dialer {
    /// The files `rusty-mux-ctl` reads by default.
    pub fn from_env() -> Self {
        Self {
            hosts: reach::default_path(),
            config: reach::default_config(),
            ssh: std::env::var_os("RUSTY_MUX_SSH"),
        }
    }

    /// The names of every known host, declared ones first; none when the
    /// files are missing or bad.
    pub fn names(&self) -> Vec<String> {
        reach::Known::load(self.hosts.as_deref(), self.config.as_deref())
            .map(|known| known.names().into_iter().map(str::to_owned).collect())
            .unwrap_or_default()
    }
}

impl Dial for Dialer {
    fn list(&self, name: &str, stop: &Stop) -> Result<Vec<Listed>, Fail> {
        let files = Files {
            hosts: self.hosts.as_deref(),
            config: self.config.as_deref(),
            ssh: self.ssh.as_deref(),
        };
        // Held until the answer is in: dropping it ends an ssh forward or a
        // TLS relay.
        let reached = reach::resolve(name, &files, stop).map_err(|r| match r.kind {
            Kind::Failed => Fail::Refused,
            Kind::Usage | Kind::Unreachable => Fail::Down,
        })?;
        let by = Instant::now() + stop.left().unwrap_or(PATIENCE);
        let stream = attach::connect(&reached.socket).map_err(|_| Fail::Down)?;
        let mut conn = Conn::new(attach::clone(&stream).map_err(|_| Fail::Down)?);
        conn.send(&Message::Hello {
            lazy_images: false,
            version: Some(rusty_mux_proto::VERSION.into()),
            features: LIST,
            resume: None,
            takeover: None,
        })
        .map_err(|_| Fail::Down)?;
        let cancel = AtomicBool::new(false);
        let mut req = Requests {
            conn: &mut conn,
            next: 1,
            by: Some(by),
            cancel: &cancel,
        };
        req.welcome().map_err(|_| Fail::Down)?;
        let answer = req
            .call(|req| Message::List { req })
            .map_err(|_| Fail::Down)?;
        let entries: Vec<&Entry> = answer
            .iter()
            .filter_map(|m| match m {
                Message::Entry { entry, .. } => Some(entry),
                _ => None,
            })
            .collect();
        Ok(summarize(&entries))
    }
}

/// The sessions of a List answer, in order, each with its windows, who is
/// attached (distinct principals, else clients) and whether a window of it
/// has blocks to show (gui-design D60).
pub fn summarize(entries: &[&Entry]) -> Vec<Listed> {
    let mut window_of_block: HashMap<BlockId, WindowId> = HashMap::new();
    let mut session_of_window: HashMap<WindowId, SessionId> = HashMap::new();
    let mut shows: HashSet<SessionId> = HashSet::new();
    let mut windows: HashMap<SessionId, usize> = HashMap::new();
    for entry in entries {
        match entry {
            Entry::Window {
                window,
                session,
                layout,
                ..
            } => {
                session_of_window.insert(*window, *session);
                *windows.entry(*session).or_default() += 1;
                if layout.is_some() {
                    shows.insert(*session);
                }
            }
            Entry::Block { block, window, .. } => {
                window_of_block.insert(*block, *window);
            }
            _ => {}
        }
    }
    let mut people: HashMap<SessionId, HashSet<String>> = HashMap::new();
    for entry in entries {
        let Entry::Client {
            client,
            attached: Some(block),
            principal,
            ..
        } = entry
        else {
            continue;
        };
        let session = window_of_block
            .get(block)
            .and_then(|w| session_of_window.get(w));
        if let Some(session) = session {
            let who = principal
                .as_ref()
                .map_or_else(|| client_id(*client), |p| p.id().to_string());
            people.entry(*session).or_default().insert(who);
        }
    }
    entries
        .iter()
        .filter_map(|entry| match entry {
            Entry::Session { session, name, .. } => Some(Listed {
                id: *session,
                name: name.clone(),
                windows: windows.get(session).copied().unwrap_or(0),
                clients: people.get(session).map_or(0, HashSet::len),
                can_show: shows.contains(session),
            }),
            _ => None,
        })
        .collect()
}

/// A client with no verified principal counts as its own person.
fn client_id(client: ClientId) -> String {
    format!("client:{client:?}")
}

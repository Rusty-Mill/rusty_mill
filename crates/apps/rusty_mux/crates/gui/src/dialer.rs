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

use crate::hub::{Dial, Fail, Listed, PATIENCE, Reach};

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
    /// The machine the window started on: its label and socket, listed as
    /// a host so the window can come back to it.
    pub home: Option<(String, PathBuf)>,
}

impl Dialer {
    /// The files `rusty-mux-ctl` reads by default.
    pub fn from_env() -> Self {
        Self {
            hosts: reach::default_path(),
            config: reach::default_config(),
            ssh: std::env::var_os("RUSTY_MUX_SSH"),
            home: None,
        }
    }

    /// The names of every known host, declared ones first; none when the
    /// files are missing or bad.
    pub fn names(&self) -> Vec<String> {
        let mut names: Vec<String> =
            reach::Known::load(self.hosts.as_deref(), self.config.as_deref())
                .map(|known| known.names().into_iter().map(str::to_owned).collect())
                .unwrap_or_default();
        // A saved host of the same name stands for itself.
        if let Some((label, _)) = self.home.as_ref().filter(|(l, _)| !names.contains(l)) {
            names.push(label.clone());
        }
        names
    }

    /// The way to host `name`: the home socket, or a saved host's address.
    fn reached(&self, name: &str, stop: &Stop) -> Result<reach::Reached, Fail> {
        if let Some((label, socket)) = &self.home
            && label == name
            && self.saved(name).is_none()
        {
            return Ok(reach::Reached::local(socket.clone()));
        }
        let files = Files {
            hosts: self.hosts.as_deref(),
            config: self.config.as_deref(),
            ssh: self.ssh.as_deref(),
        };
        reach::resolve(name, &files, stop).map_err(|r| match r.kind {
            Kind::Failed => Fail::Refused,
            Kind::Usage | Kind::Unreachable => Fail::Down,
        })
    }

    fn saved(&self, name: &str) -> Option<()> {
        let known = reach::Known::load(self.hosts.as_deref(), self.config.as_deref()).ok()?;
        known.find(name).map(|_| ())
    }
}

impl Dial for Dialer {
    fn reach(&self, name: &str, stop: &Stop) -> Result<Reach, Fail> {
        let reached = self.reached(name, stop)?;
        Ok(Reach {
            socket: reached.socket.clone(),
            keep: Box::new(reached),
        })
    }

    fn list(&self, name: &str, stop: &Stop) -> Result<Vec<Listed>, Fail> {
        // Held until the answer is in: dropping it ends an ssh forward or a
        // TLS relay.
        let reached = self.reached(name, stop)?;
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
    let mut shown: HashMap<SessionId, WindowId> = HashMap::new();
    let mut block_in: HashMap<WindowId, BlockId> = HashMap::new();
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
                    shown.entry(*session).or_insert(*window);
                }
            }
            Entry::Block { block, window, .. } => {
                window_of_block.insert(*block, *window);
                block_in.entry(*window).or_insert(*block);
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
            Entry::Session {
                session,
                name,
                active,
                ..
            } => Some(Listed {
                id: *session,
                // The active window if it shows, else the first that does.
                block: active
                    .filter(|w| session_of_window.get(w) == Some(session))
                    .filter(|w| block_in.contains_key(w))
                    .or_else(|| shown.get(session).copied())
                    .and_then(|w| block_in.get(&w).copied()),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_home_machine_is_a_host_unless_a_saved_one_has_its_name() {
        let home = Some(("vm".to_owned(), PathBuf::from("/run/home.sock")));
        let dialer = Dialer {
            home: home.clone(),
            ..Dialer::default()
        };
        assert_eq!(dialer.names(), ["vm"]);
        let reached = dialer
            .reached("vm", &Stop::after(std::time::Duration::from_secs(1)))
            .map_err(|_| ())
            .expect("home reaches its socket");
        assert_eq!(reached.socket, PathBuf::from("/run/home.sock"));
        // With no files, any other name is unknown, so down.
        let other = dialer.reached("elsewhere", &Stop::after(std::time::Duration::from_secs(1)));
        assert!(matches!(other, Err(Fail::Down)));
    }
}

//! The other hosts the switcher lists (C58, gui-design D102, D126): each
//! saved or declared host is asked for its sessions while the switcher is
//! open.
//!
//! The ask runs on a worker thread per host, never on the GUI's event loop,
//! because a host's address can block where no deadline reaches
//! (`Relay::start`, the TLS relay, is synchronous). The caller bounds the
//! wait: a host that has not answered by its deadline shows as down, and its
//! worker is left to finish alone. Every ask carries a serial number
//! that is unique across hosts and asks, and an answer is taken only while
//! its host is still waiting for that very serial, so a late answer
//! never overwrites a newer Retry or a switcher that has been closed.
//!
//! [`State`] is the pure part (no threads, no clock but the one it is given);
//! [`Hub`] runs it on a pump thread and tells the window when it changed.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::{Duration, Instant};

use rusty_mux_client::stop::Stop;
use rusty_mux_core::{BlockId, SessionId};
use rusty_term::gui::source::{HostGroup, HostState, SessionChoice};

use crate::keys::Keys;

/// How long a host gets, connecting and listing.
pub const PATIENCE: Duration = Duration::from_secs(10);

/// How often the pump looks at the clock for a host past its deadline.
const TICK: Duration = Duration::from_millis(100);

/// One session of a host, as it answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    pub id: SessionId,
    /// A block of the window a switch shows (3c), when it has one.
    pub block: Option<BlockId>,
    pub name: String,
    pub windows: usize,
    pub clients: usize,
    /// It has a window with blocks to show.
    pub can_show: bool,
}

/// Why a host gave no sessions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fail {
    /// No address answered, or the server did not.
    Down,
    /// Its pinned certificate changed, or the files that reach it are bad:
    /// the row asks the user to sign in again (D102).
    Refused,
}

/// Asks a host for its sessions. The port the hub works through, so a test
/// can stall one host and answer another.
pub trait Dial: Send + Sync + 'static {
    /// Host `name`'s sessions, giving up once `stop` says so; it may still
    /// block past that, which the caller does not wait for.
    fn list(&self, name: &str, stop: &Stop) -> Result<Vec<Listed>, Fail>;

    /// The socket that reaches host `name`, and what keeps the way open
    /// (an ssh forward, a TLS relay), for a window pointed at it. May block
    /// like [`Dial::list`].
    fn reach(&self, _name: &str, _stop: &Stop) -> Result<Reach, Fail> {
        Err(Fail::Down)
    }
}

/// A way to a host: its socket, and what must live as long as it is used.
pub struct Reach {
    pub socket: std::path::PathBuf,
    pub keep: Box<dyn std::any::Any + Send>,
}

/// What the host last said.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Settled {
    Never,
    Up,
    Down,
    Refused,
}

/// An ask on its way: which one, and when the caller stops waiting.
#[derive(Clone, Copy, Debug)]
struct Flight {
    serial: u64,
    deadline: Instant,
}

struct Host {
    name: String,
    settled: Settled,
    flight: Option<Flight>,
    sessions: Vec<Listed>,
}

/// The hosts and what is known of each. See the module docs.
pub struct State {
    hosts: Vec<Host>,
    open: bool,
    next: u64,
    patience: Duration,
    keys: Keys<SessionId>,
    /// The host the window shows: not listed among the others, its
    /// sessions are the first group (D102).
    current: Option<String>,
}

/// An ask to start: host index and serial.
pub type Ask = (usize, u64);

impl State {
    pub fn new(names: Vec<String>, current: Option<String>, patience: Duration) -> Self {
        let host = |name| Host {
            name,
            settled: Settled::Never,
            flight: None,
            sessions: Vec::new(),
        };
        Self {
            hosts: names.into_iter().map(host).collect(),
            open: false,
            next: 0,
            patience,
            keys: Keys::default(),
            current,
        }
    }

    fn start(&mut self, index: usize, now: Instant) -> Ask {
        self.next += 1;
        let serial = self.next;
        self.hosts[index].flight = Some(Flight {
            serial,
            deadline: now + self.patience,
        });
        (index, serial)
    }

    /// The switcher opened: ask every host again. A host that is up keeps
    /// its sessions meanwhile.
    pub fn open(&mut self, now: Instant) -> Vec<Ask> {
        self.open = true;
        let others: Vec<usize> = (0..self.hosts.len())
            .filter(|&i| !self.is_current(i))
            .collect();
        others.into_iter().map(|i| self.start(i, now)).collect()
    }

    fn is_current(&self, index: usize) -> bool {
        self.current.as_deref() == Some(self.hosts[index].name.as_str())
    }

    /// The window now shows host `name` (`None`: the machine it started on).
    pub fn show(&mut self, name: Option<String>) {
        self.current = name;
        for index in 0..self.hosts.len() {
            if self.is_current(index) {
                self.hosts[index].flight = None;
            }
        }
    }

    /// The host `key` names and its session `session`, for a switch.
    pub fn pick(&self, key: u64, session: u64) -> Option<(String, Listed)> {
        let host = self.hosts.get(usize::try_from(key).ok()?)?;
        let id = self.keys.id(session)?;
        let listed = host.sessions.iter().find(|s| s.id == id)?;
        Some((host.name.clone(), listed.clone()))
    }

    /// The switcher closed: nothing is waited for, and what is still on its
    /// way is dropped when it arrives.
    pub fn close(&mut self) {
        self.open = false;
        for host in &mut self.hosts {
            host.flight = None;
        }
    }

    /// Retry or Sign in again on host `key`: a new ask, which makes any
    /// older one stale. Only a host that is down or refused, and only while
    /// the switcher is open.
    pub fn retry(&mut self, key: u64, now: Instant) -> Option<Ask> {
        let index = usize::try_from(key)
            .ok()
            .filter(|&i| i < self.hosts.len() && !self.is_current(i))?;
        let down = matches!(self.hosts[index].settled, Settled::Down | Settled::Refused);
        (self.open && down).then(|| self.start(index, now))
    }

    /// An answer for ask `(index, serial)`; whether it changed what is shown.
    /// A stale one (a newer ask, a closed switcher, a deadline already
    /// passed) changes nothing.
    pub fn finish(&mut self, (index, serial): Ask, result: Result<Vec<Listed>, Fail>) -> bool {
        let Some(host) = self.hosts.get_mut(index) else {
            return false;
        };
        if host.flight.map(|f| f.serial) != Some(serial) {
            return false;
        }
        host.flight = None;
        match result {
            Ok(sessions) => {
                host.settled = Settled::Up;
                host.sessions = sessions;
            }
            Err(fail) => {
                host.settled = match fail {
                    Fail::Down => Settled::Down,
                    Fail::Refused => Settled::Refused,
                };
                host.sessions.clear();
            }
        }
        true
    }

    /// Hosts whose deadline has passed are down; whether any was.
    pub fn expire(&mut self, now: Instant) -> bool {
        let mut changed = false;
        for host in &mut self.hosts {
            if host.flight.is_some_and(|f| now >= f.deadline) {
                host.flight = None;
                host.settled = Settled::Down;
                host.sessions.clear();
                changed = true;
            }
        }
        changed
    }

    /// The groups the switcher lists, in host order.
    pub fn groups(&mut self) -> Vec<HostGroup> {
        let keys = &mut self.keys;
        let current = self.current.clone();
        self.hosts
            .iter()
            .enumerate()
            .filter(|(_, host)| current.as_deref() != Some(host.name.as_str()))
            .map(|(index, host)| {
                let waiting = host.flight.is_some();
                // A host not yet asked (the switcher never opened) has
                // nothing to show but Retry.
                let state = match (host.settled, waiting) {
                    (Settled::Never, true) => HostState::Connecting,
                    (Settled::Up, _) => HostState::Up,
                    (Settled::Down | Settled::Refused, true) => HostState::Down { retrying: true },
                    (Settled::Refused, false) => HostState::Refused,
                    (Settled::Never | Settled::Down, false) => HostState::Down { retrying: false },
                };
                HostGroup {
                    key: index as u64,
                    name: host.name.clone(),
                    state,
                    sessions: host
                        .sessions
                        .iter()
                        .map(|s| SessionChoice {
                            key: keys.key(s.id),
                            name: s.name.clone(),
                            windows: s.windows,
                            clients: s.clients,
                            current: false,
                            can_show: s.can_show,
                        })
                        .collect(),
                }
            })
            .collect()
    }
}

/// The hosts to list and how to ask them, as `Start` carries them.
#[derive(Clone)]
pub struct Hosts {
    pub names: Vec<String>,
    /// The one of `names` the window shows at the start, if any.
    pub current: Option<String>,
    pub dial: Arc<dyn Dial>,
}

impl std::fmt::Debug for Hosts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(&self.names).finish()
    }
}

impl PartialEq for Hosts {
    fn eq(&self, other: &Self) -> bool {
        self.names == other.names
            && self.current == other.current
            && Arc::ptr_eq(&self.dial, &other.dial)
    }
}

impl Eq for Hosts {}

/// What the pump tells: the groups, after any change.
type Told = Box<dyn Fn(Vec<HostGroup>) -> bool + Send>;

/// What reaches the pump.
enum Msg {
    /// A host answered ask `.0`.
    Answer(Ask, Result<Vec<Listed>, Fail>),
    /// Asks were started or dropped: tell the window now, not at the tick.
    Wake,
}

struct Inner {
    state: Mutex<State>,
    dial: Arc<dyn Dial>,
    msgs: Sender<Msg>,
}

/// The hosts, asked on threads of their own while the switcher is open.
pub struct Hub(Arc<Inner>);

impl Hub {
    /// A hub over `names`, asking through `dial`, with the pump thread
    /// telling `told` after each change; the pump ends when `told` says
    /// `false` (the window is gone) or the hub is dropped.
    pub fn new(
        names: Vec<String>,
        current: Option<String>,
        dial: Arc<dyn Dial>,
        patience: Duration,
        told: impl Fn(Vec<HostGroup>) -> bool + Send + 'static,
    ) -> Self {
        let (msgs, received) = channel();
        let inner = Arc::new(Inner {
            state: Mutex::new(State::new(names, current, patience)),
            dial,
            msgs,
        });
        let weak = Arc::downgrade(&inner);
        std::thread::Builder::new()
            .name("hub-pump".into())
            .spawn(move || pump(&weak, &received, Box::new(told)))
            .ok();
        Self(inner)
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.0.lock()
    }

    /// Whether any host is listed.
    pub fn is_empty(&self) -> bool {
        self.state().hosts.is_empty()
    }

    /// The groups now, for the strip's session.
    pub fn groups(&self) -> Vec<HostGroup> {
        self.state().groups()
    }

    /// The switcher opened or closed.
    pub fn switcher(&self, open: bool) {
        let asks = match open {
            true => self.state().open(Instant::now()),
            false => {
                self.state().close();
                Vec::new()
            }
        };
        self.spawn(asks);
    }

    /// Retry or Sign in again on host `key`.
    pub fn retry(&self, key: u64) {
        let ask = self.state().retry(key, Instant::now());
        self.spawn(ask.into_iter().collect());
    }

    /// Host `key`'s session `session` as listed, and the host's name.
    pub fn pick(&self, key: u64, session: u64) -> Option<(String, Listed)> {
        self.state().pick(key, session)
    }

    /// How to reach a host.
    pub fn dial(&self) -> Arc<dyn Dial> {
        Arc::clone(&self.0.dial)
    }

    /// The window now shows host `name`: it leaves the others, and the
    /// one shown before returns to them.
    pub fn show(&self, name: Option<String>) {
        self.state().show(name);
        let _ = self.0.msgs.send(Msg::Wake);
    }

    fn spawn(&self, asks: Vec<Ask>) {
        for ask in asks {
            let (name, patience) = {
                let state = self.state();
                (state.hosts[ask.0].name.clone(), state.patience)
            };
            let (dial, msgs) = (self.0.dial.clone(), self.0.msgs.clone());
            let stop = Stop::after(patience);
            // With no thread to ask on, the deadline marks the host down.
            let _ = std::thread::Builder::new()
                .name("hub-host".into())
                .spawn(move || {
                    let result = dial.list(&name, &stop);
                    // The pump is gone with the window.
                    let _ = msgs.send(Msg::Answer(ask, result));
                });
        }
        let _ = self.0.msgs.send(Msg::Wake);
    }
}

/// Takes answers and deadlines, and tells `told` after each change.
fn pump(inner: &Weak<Inner>, received: &Receiver<Msg>, told: Told) {
    let mut last = inner.upgrade().map(|i| i.groups());
    loop {
        let msg = received.recv_timeout(TICK);
        let Some(inner) = inner.upgrade() else {
            return;
        };
        let groups = {
            let mut state = inner.lock();
            if let Ok(Msg::Answer(ask, result)) = msg {
                state.finish(ask, result);
            }
            state.expire(Instant::now());
            state.groups()
        };
        if last.as_ref() != Some(&groups) {
            if !told(groups.clone()) {
                return;
            }
            last = Some(groups);
        }
    }
}

impl Inner {
    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn groups(&self) -> Vec<HostGroup> {
        self.lock().groups()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc::{Receiver as Rx, Sender as Tx};

    fn session(n: u8) -> Listed {
        Listed {
            id: SessionId::from_uuid(rusty_uuid::Uuid::from_bytes([n; 16])),
            block: None,
            name: format!("s{n}"),
            windows: 1,
            clients: 1,
            can_show: true,
        }
    }

    fn state() -> State {
        State::new(
            vec!["box".into(), "nas".into()],
            None,
            Duration::from_secs(10),
        )
    }

    fn of(state: &mut State, i: usize) -> HostState {
        state.groups()[i].state
    }

    #[test]
    fn opening_asks_every_host_and_answers_make_them_up() {
        let (mut s, now) = (state(), Instant::now());
        let asks = s.open(now);
        assert_eq!(asks.len(), 2);
        assert_eq!(of(&mut s, 0), HostState::Connecting);
        assert!(s.finish(asks[0], Ok(vec![session(1)])));
        assert!(s.finish(asks[1], Err(Fail::Down)));
        assert_eq!(of(&mut s, 0), HostState::Up);
        assert_eq!(s.groups()[0].sessions.len(), 1);
        assert_eq!(of(&mut s, 1), HostState::Down { retrying: false });
    }

    #[test]
    fn a_refused_host_asks_to_sign_in_again() {
        let (mut s, now) = (state(), Instant::now());
        let asks = s.open(now);
        s.finish(asks[1], Err(Fail::Refused));
        assert_eq!(of(&mut s, 1), HostState::Refused);
    }

    #[test]
    fn a_late_answer_cannot_overwrite_a_newer_retry() {
        let (mut s, now) = (state(), Instant::now());
        let asks = s.open(now);
        s.finish(asks[1], Err(Fail::Down));
        let retry = s.retry(1, now).expect("retry");
        assert_eq!(of(&mut s, 1), HostState::Down { retrying: true });
        // The first ask's answer arrives after the Retry began: ignored.
        assert!(!s.finish(asks[1], Ok(vec![session(2)])));
        assert_eq!(of(&mut s, 1), HostState::Down { retrying: true });
        assert!(s.finish(retry, Ok(vec![session(2)])));
        assert_eq!(of(&mut s, 1), HostState::Up);
        // A second Retry of a host that is up asks nothing.
        assert_eq!(s.retry(1, now), None);
    }

    #[test]
    fn a_late_answer_cannot_reach_a_closed_switcher() {
        let (mut s, now) = (state(), Instant::now());
        let asks = s.open(now);
        s.close();
        assert!(!s.finish(asks[0], Ok(vec![session(1)])));
        assert!(s.groups()[0].sessions.is_empty());
        // And a reopened one takes only its own asks.
        let again = s.open(now);
        assert!(!s.finish(asks[1], Ok(vec![session(1)])));
        assert!(s.finish(again[1], Ok(vec![session(1)])));
        // Retry needs the switcher open.
        s.close();
        assert_eq!(s.retry(0, now), None);
    }

    #[test]
    fn a_host_past_its_deadline_is_down_and_its_late_answer_is_dropped() {
        let (mut s, now) = (state(), Instant::now());
        let asks = s.open(now);
        s.finish(asks[0], Ok(vec![session(1)]));
        assert!(!s.expire(now + Duration::from_secs(9)));
        assert!(s.expire(now + Duration::from_secs(10)));
        assert_eq!(of(&mut s, 1), HostState::Down { retrying: false });
        assert!(!s.finish(asks[1], Ok(vec![session(2)])), "too late");
        assert_eq!(of(&mut s, 0), HostState::Up, "the answered one stays");
    }

    #[test]
    fn a_host_that_is_up_keeps_its_sessions_while_asked_again() {
        let (mut s, now) = (state(), Instant::now());
        let asks = s.open(now);
        s.finish(asks[0], Ok(vec![session(1)]));
        s.close();
        s.open(now);
        assert_eq!(of(&mut s, 0), HostState::Up);
        assert_eq!(s.groups()[0].sessions.len(), 1);
    }

    #[test]
    fn a_session_keeps_its_key_across_answers() {
        let (mut s, now) = (state(), Instant::now());
        let asks = s.open(now);
        s.finish(asks[0], Ok(vec![session(1), session(2)]));
        let first = s.groups()[0].sessions[1].key;
        s.close();
        let asks = s.open(now);
        s.finish(asks[0], Ok(vec![session(2)]));
        let again = s.groups()[0].sessions[0].key;
        assert_eq!(first, again);
        assert_eq!(s.pick(0, first).map(|p| p.1.id), Some(session(2).id));
    }

    #[test]
    fn the_host_shown_leaves_the_others_and_the_one_left_returns() {
        let (mut s, now) = (state(), Instant::now());
        let asks = s.open(now);
        s.finish(asks[0], Ok(vec![session(1)]));
        s.finish(asks[1], Ok(vec![session(2)]));
        let key = s.groups()[0].sessions[0].key;
        let (name, listed) = s.pick(0, key).expect("picked");
        assert_eq!((name.as_str(), listed.id), ("box", session(1).id));
        // The window now shows box: only nas is another host, and box
        // cannot be retried or asked.
        s.show(Some("box".into()));
        let names: Vec<String> = s.groups().into_iter().map(|g| g.name).collect();
        assert_eq!(names, ["nas"]);
        assert_eq!(s.retry(0, now), None);
        assert_eq!(s.open(now).len(), 1);
        // Back to the first: box returns, as it was last listed.
        s.show(None);
        assert_eq!(s.groups().len(), 2);
        assert_eq!(s.pick(9, key), None, "no such host");
    }

    /// One host never answers until released; the other answers at once.
    struct Synthetic {
        release: Mutex<Rx<()>>,
        asked: AtomicUsize,
    }

    impl Dial for Synthetic {
        fn list(&self, name: &str, _: &Stop) -> Result<Vec<Listed>, Fail> {
            self.asked.fetch_add(1, Ordering::SeqCst);
            if name == "stalled" {
                // A connect that ignores its deadline, as Relay::start does.
                let _ = self.release.lock().expect("lock").recv();
                return Ok(vec![session(9)]);
            }
            Ok(vec![session(1)])
        }
    }

    fn wait_for(
        told: &Rx<Vec<HostGroup>>,
        within: Duration,
        ok: impl Fn(&[HostGroup]) -> bool,
    ) -> Vec<HostGroup> {
        let end = Instant::now() + within;
        loop {
            let left = end.saturating_duration_since(Instant::now());
            let groups = told.recv_timeout(left).expect("told in time");
            if ok(&groups) {
                return groups;
            }
        }
    }

    #[test]
    fn a_stalled_host_never_holds_up_a_healthy_one_or_the_caller() {
        let (release, hold): (Tx<()>, Rx<()>) = channel();
        let dial = Arc::new(Synthetic {
            release: Mutex::new(hold),
            asked: AtomicUsize::new(0),
        });
        let (tell, told) = channel();
        let hub = Hub::new(
            vec!["stalled".into(), "healthy".into()],
            None,
            dial.clone(),
            Duration::from_millis(300),
            move |groups| tell.send(groups).is_ok(),
        );
        let started = Instant::now();
        hub.switcher(true);
        // The caller was not held: opening returned at once.
        assert!(started.elapsed() < Duration::from_millis(250));
        let up = wait_for(&told, Duration::from_secs(5), |g| {
            g[1].state == HostState::Up
        });
        assert_eq!(up[0].state, HostState::Connecting, "the stalled one waits");
        assert_eq!(up[1].sessions.len(), 1);
        // Past its deadline the stalled host is down; the healthy one stays.
        let down = wait_for(&told, Duration::from_secs(5), |g| {
            g[0].state == HostState::Down { retrying: false }
        });
        assert_eq!(down[1].state, HostState::Up);
        // It answers late, after the deadline: nothing changes.
        release.send(()).expect("release");
        std::thread::sleep(Duration::from_millis(400));
        let now = hub.groups();
        assert_eq!(now[0].state, HostState::Down { retrying: false });
        assert!(now[0].sessions.is_empty(), "the late answer was dropped");
        assert_eq!(dial.asked.load(Ordering::SeqCst), 2);
    }
}

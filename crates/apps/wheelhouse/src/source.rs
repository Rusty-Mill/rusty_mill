//! One server session as the GUI window's source.
//!
//! [`attach`] says Hello on a control connection, picks the window and
//! reads the session: its windows, their layouts and the clients. The
//! window shows one server window at a time, the session's active one, and
//! the top strip shows the rest (handoff D105). [`MuxSource`] opens a
//! connection per shown block and
//! attaches it; the window drops a pane to detach its block. The focus is
//! the window's on the server (C41): a move here is told with
//! `FocusBlock`, a move by another client comes back as `FocusChanged`.
//! Only the focused block's lease is held, so other clients can type into
//! the rest, and only a leased block is resized (pack D102). The control
//! connection also reads what the blocks' headers say ([`Headers`]).
//!
//! When the control connection ends, [`Events`] takes this client and its
//! blocks' clients over on a fresh one, telling the window how it goes
//! with [`Link`] (gui-design D62, handoff D110-D113): inside the server's
//! grace it tries on the TUI's schedule; after, or when the server let the
//! client go, it waits for the user's Retry, which attaches anew.

use std::collections::{HashMap, HashSet};
use std::net::Shutdown;
#[cfg(unix)]
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{
    Receiver as Inbox, RecvTimeoutError, Sender, SyncSender, TrySendError, channel, sync_channel,
};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

#[cfg(windows)]
use platform_windows::WindowsUnixStream as UnixStream;
use rusty_mux_client::Conn;
use rusty_mux_client::attach::{
    CONTROL, HANDSHAKE, Missed, Opened, PANE, Plan, Requests, Welcomed, backoff, clone, connect,
    first_session_name, reach_with, take_over_with,
};
use rusty_mux_client::checkpoint::{HistoryReceiver, Receiver};
use rusty_mux_client::forward::{self, Spec, Want};
use rusty_mux_client::older::Older;
use rusty_mux_core::{
    BlockId, ClientId, Event, Layout, Selection, SessionId, Side, Size, WindowId,
};
use rusty_mux_proto::MAX_CLIPBOARD;
use rusty_mux_proto::schema::Value;
use rusty_mux_proto::{Entry, Features, Launch, Message, Program, ShowTo, Takeover};
use rusty_term::backend::BackendHandle;
use rusty_term::gui::source::{
    Act, BlockInfo, Bound, Detached, Dir, DownloadDone, DownloadProgress, Explore, Explored, Feed,
    Float as Pane, ForwardDone, Link, ListDone, Listed, Notice, OpenDone, PaneIo, Remote,
    RerunDone, Session, Show, Source, Take, Tree, UploadDone, UploadProgress, action_names,
};

use crate::floats;
use crate::headers::{Call, Effect, Headers};
use crate::hub::{self, Hosts, Hub};
use crate::keys::Keys;
use crate::lease::{Ask as LeaseAsk, Lease};
use crate::session::{Change, Model, StripKeys, local_host};
use crate::tree::tree;
use crate::workspace::{Answers, Port as WorkspacePort, Workspace};

/// What the GUI's control connection asks for: the TUI's set, plus names
/// for the strip and who each client is, to count them, and block calls
/// and the events that say a block's folder, status or foreground program
/// changed, for its header (handoff D105), and launches, for a block that
/// runs a chosen program or starts in a chosen folder. Floats (C42), for
/// blocks drawn over the layout, which the window draws and edits. A server without
/// some grants the rest, and the chrome shows less.
pub const GUI: Features = CONTROL
    .union(Features::LABELS)
    .union(Features::IDENTITY)
    .union(Features::BLOCK_CALL)
    .union(Features::STATUS)
    .union(Features::TERMINAL_EVENTS)
    .union(Features::PROCESS)
    .union(Features::MORE_PROGRAM_EVENTS)
    .union(Features::LAUNCH)
    .union(Features::FLOATS)
    .union(Features::SHOW_SESSION)
    .union(Features::AGENT_META)
    .union(Features::CLIENT_ACTIONS)
    // Listing needs ARCHIVE and replay ARCHIVE_REPLAY: each is checked on
    // its own, so both are asked for.
    .union(Features::ARCHIVE)
    .union(Features::ARCHIVE_REPLAY);

/// What a block's connection asks for: the panes' features, and the input
/// gate's grants and lease requests, so an owner-only block can be taken
/// over (handoff D153), and folder listings, for the palette's directory
/// browse (D78), and file uploads (C82). [`PANE`] asks for clipboard reads
/// (C54), which the window answers by its policy, and for `BLOCK_CALL` and
/// `WORKSPACE` and `WORKSPACE_STATUS` (D349, D373), which the explorer panel's
/// tree uses on the pane's own connection (D99).
pub const BLOCK: Features = PANE
    .union(Features::INPUT_GATE)
    .union(Features::LEASE_REQUESTS)
    .union(Features::BACKGROUND_HISTORY)
    .union(Features::BLOCK_CALL)
    .union(Features::DIR_LISTING)
    .union(Features::PORT_FORWARD)
    .union(Features::UPLOAD)
    .union(Features::DOWNLOAD);

/// Never set: the handshakes here are not cancelled.
static NEVER: AtomicBool = AtomicBool::new(false);

/// Feed steps a block's reader keeps ahead of the window's parser.
const FEED_AHEAD: usize = 16;

/// How long the server keeps a client whose connection ended (handoff
/// D44, the server's `ORPHAN_GRACE`): the reconnecting banner's countdown.
const GRACE: Duration = Duration::from_secs(30);

/// The size a new block gets when there is none to attach to.
const FIRST_SIZE: (u16, u16) = (80, 24);

/// A server window, attached: its source, the layout to show first and
/// the control connection that tells of changes.
pub struct Attached {
    /// The block that took the focus, and its pane key.
    pub block: BlockId,
    pub focus: u64,
    pub source: MuxSource,
    pub first: Tree,
    pub events: Events,
}

/// What the blocks this client makes run.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Start {
    /// The program and folder of a new session's first block. Its folder
    /// is also where a split or a new window starts when the folder of
    /// the block it goes beside isn't known.
    pub first: Launch,
    /// The program of the blocks made later, by a split or a new window;
    /// `None` is the server's default shell.
    pub shell: Option<Program>,
    /// The other hosts the switcher lists and how to ask them (C58);
    /// `None` lists none.
    pub hosts: Option<Hosts>,
}

/// Connects to the server at `socket` and picks `block`'s window, or that
/// of a new session's block without one; that block takes the focus.
pub fn attach(socket: &Path, block: Option<BlockId>) -> Result<Attached, String> {
    attach_with(socket, block, Start::default())
}

/// [`attach`], with new blocks running what `start` says. `start.first`
/// is used only when there is no `block` to show.
pub fn attach_with(
    socket: &Path,
    block: Option<BlockId>,
    start: Start,
) -> Result<Attached, String> {
    let hub = Arc::new(OnceLock::new());
    let at = At {
        base: 0,
        far: None,
        keep: None,
        hub: Arc::clone(&hub),
    };
    let attached = attach_at(socket, block, &start, at)?;
    *lock(&attached.source.0.start) = start.clone();
    if let Some(Hosts {
        names,
        dial,
        current,
    }) = start.hosts.filter(|h| !h.names.is_empty())
    {
        // Told through the window once it follows; before that, nowhere.
        let told = Arc::downgrade(&attached.source.0);
        let made = Hub::new(names, current, dial, hub::PATIENCE, move |groups| {
            let Some(cell) = told.upgrade() else {
                return false;
            };
            let remote = lock(&cell.current().remote).clone();
            remote.is_none_or(|remote| remote.hosts(groups))
        });
        let _ = hub.set(made);
    }
    Ok(attached)
}

/// Where an attach goes: past the keys already given out, to this host
/// (`None` for the machine the window started on), keeping the way to it
/// alive, and listing the hub's hosts.
struct At {
    base: u64,
    far: Option<String>,
    keep: Option<Box<dyn std::any::Any + Send>>,
    hub: Arc<OnceLock<Hub>>,
}

fn attach_at(
    socket: &Path,
    block: Option<BlockId>,
    start: &Start,
    at: At,
) -> Result<Attached, String> {
    let start = start.clone();
    let start_cwd = match at.far {
        Some(_) => None,
        None => start.first.cwd.clone(),
    };
    let host = host_id(socket);
    // Pinned: this and every later connection of the client go to one place.
    let socket = host.as_deref().map_or(socket, Path::new);
    let (stream, mut conn) = hello(socket)?;
    let mut req = Requests {
        conn: &mut conn,
        next: 1,
        by: Some(Instant::now() + HANDSHAKE),
        cancel: &NEVER,
    };
    let welcomed = req.welcome()?;
    if !welcomed
        .features
        .contains(Features::INSPECT.union(Features::LAYOUT))
    {
        return Err("the server cannot show a window's layout".into());
    }
    let block = match block {
        Some(block) => block,
        None => {
            let size = Size::new(FIRST_SIZE.0, FIRST_SIZE.1).map_err(|e| e.to_string())?;
            req.create_with(size, first_session_name(welcomed.features), start.first)?
        }
    };
    let entries = req.call(|req| Message::List { req })?;
    let follows_active = welcomed.features.contains(Features::ACTIVE_WINDOW);
    let label = at.far.clone().unwrap_or_else(local_host);
    let mut model = Model::from_list(&entries, block, label, follows_active)?;
    model.set_me(welcomed.client);
    model.set_knows_agents(welcomed.features.contains(Features::AGENT_META));
    let calls_blocks = welcomed.features.contains(Features::BLOCK_CALL);
    let next = req.next;
    let layout = model.view().0.cloned().unwrap_or(Layout::Block(block));
    let (asks, inbox) = std::sync::mpsc::channel();
    let state = Arc::new(State {
        takeovers: Arc::default(),
        socket: socket.to_owned(),
        host,
        control: Mutex::new(control_conn(clone(&stream)?)),
        next: AtomicU64::new(next),
        tells_focus: welcomed.features.contains(Features::FOCUS),
        edits_layout: welcomed.features.contains(Features::LAYOUT_EDIT),
        selects: follows_active,
        floats: welcomed.features.contains(Features::FLOATS),
        edits: Mutex::new(HashSet::new()),
        opened: Mutex::new(HashSet::new()),
        calls_blocks,
        shows: welcomed.features.contains(Features::SHOW_SESSION),
        acts: welcomed.features.contains(Features::CLIENT_ACTIONS),
        archives: welcomed
            .features
            .contains(Features::ARCHIVE.union(Features::ARCHIVE_REPLAY)),
        archive_asks: Mutex::new(HashMap::new()),
        pair: rusty_mux_client::pair::Settings::from_env(|name| std::env::var(name).ok()).ok(),
        session: Mutex::new(model.session_id()),
        switch: Mutex::new(None),
        shown: Mutex::new(Shown::at(at.base)),
        asks: Mutex::new(asks),
        cwd: start_cwd,
        folders: Mutex::new(HashMap::new()),
        shell: start.shell,
        remote: Mutex::new(None),
        workspace: Mutex::new(None),
        hub: at.hub,
        far: at.far.is_some(),
        dead: Arc::default(),
        attach: Mutex::default(),
        _keep: Mutex::new(at.keep),
    });
    let (first, focus) = {
        let mut shown = state.shown();
        let first = tree(&layout, &mut shown.keys);
        let focus = shown.keys.key(block);
        shown.focus = Some(focus);
        shown.window = Some(model.shown());
        // Not the stand-in `layout`: a float-only window has no tile.
        shown.tiled = model.view().0.map(Layout::blocks).unwrap_or_default();
        (first, focus)
    };
    state.tell_focus(block);
    let mut events = Events {
        state: Arc::clone(&state),
        conn,
        model,
        headers: Headers::default(),
        me: welcomed.takeover,
        asks: inbox,
        older: Older::check(GUI, welcomed.features, welcomed.version.as_deref()),
    };
    events.follow_blocks();
    events.take_headers(&entries);
    Ok(Attached {
        block,
        focus,
        source: MuxSource(Arc::new(Cell {
            cur: Mutex::new(state),
            start: Mutex::new(Start::default()),
            latest: AtomicU64::new(0),
        })),
        first,
        events,
    })
}

/// The server's pinned destination: `socket` with every link resolved, as an
/// absolute UTF-8 path. Every connection of the client goes to this path and
/// persisted consent is named by it, so the name is the destination reached,
/// not a path that can be pointed elsewhere later. `None` where it cannot be
/// pinned (no such path, not UTF-8, too long to connect to, not Unix): consent
/// then stays with the window and the path given is used as it was.
fn host_id(socket: &Path) -> Option<String> {
    if !cfg!(unix) {
        return None;
    }
    let path = socket.canonicalize().ok()?;
    // A name the connection could not use is no pin: keep the path given.
    rusty_mux_proto::endpoint::check_socket_path(&path).ok()?;
    path.to_str().map(str::to_owned)
}

/// Connects to `socket` and says the GUI's Hello, asking for no takeover.
fn hello(socket: &Path) -> Result<(UnixStream, Conn<UnixStream>), String> {
    let stream = connect(socket)?;
    let mut conn = Conn::new(clone(&stream)?);
    conn.send(&Message::Hello {
        lazy_images: false,
        version: Some(rusty_mux_proto::VERSION.into()),
        features: GUI,
        resume: None,
        takeover: None,
    })
    .map_err(|e| e.to_string())?;
    Ok((stream, conn))
}

/// What the user asked of a lost connection (gui-design D62).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ask {
    /// "Retry now" or "Retry".
    Retry,
    /// "Stop trying".
    Stop,
}

/// What the client and the window share.
struct State {
    socket: PathBuf,
    /// Held while a takeover of the server's clients runs, by the control
    /// connection's recovery and by a pane's own, so one never spends a
    /// token the other has read.
    takeovers: Arc<Mutex<()>>,
    /// [`host_id`] of the socket, pinned at attach: `socket` is that same path.
    host: Option<String>,
    control: Mutex<Conn<UnixStream>>,
    next: AtomicU64,
    /// The server takes `FocusBlock` (C41).
    tells_focus: bool,
    /// The server takes `MoveBlock`, so a detached block can be put back
    /// (D61); without, none is listed.
    edits_layout: bool,
    /// The server takes `SelectWindow` and tells the active window.
    selects: bool,
    /// The server floats blocks (C42): the window draws and edits them.
    floats: bool,
    /// The requests that place a float, until they are answered: one the
    /// server refuses tells the window where the float is, so it snaps back.
    edits: Mutex<HashSet<u64>>,
    /// The `Sync`s sent after a pane opened, until answered: its client is
    /// this window's from then, which changes who a header calls another
    /// client holding input.
    opened: Mutex<HashSet<u64>>,
    /// The server answers `BlockCall`, which the headers read with.
    calls_blocks: bool,
    /// The server takes `ShowSession` (C64).
    shows: bool,
    /// The server takes client actions (C44).
    acts: bool,
    /// The server lists and replays archived runs (C84, gui-design D112).
    archives: bool,
    /// Who waits for an archive listing or replay, by request number.
    archive_asks: Mutex<HashMap<u64, ListDone>>,
    /// Where ctl makes pairing tokens, when `RUSTY_MUX_PAIR_*` says (C57).
    pair: Option<rusty_mux_client::pair::Settings>,
    /// The session shown, where a new window goes.
    session: Mutex<SessionId>,
    /// The session the user picked, for the events reader to show.
    switch: Mutex<Option<SessionId>>,
    shown: Mutex<Shown>,
    /// Where the window's Retry and Stop go, for the events reader.
    asks: Mutex<Sender<Ask>>,
    /// Where a split or a new window starts when its neighbour's folder
    /// isn't known.
    cwd: Option<String>,
    /// Each block's folder, as its header last read it.
    folders: Mutex<HashMap<BlockId, String>>,
    /// What a split or a new window runs.
    shell: Option<Program>,
    /// Where the explorer panel's snapshots go, once the window follows.
    remote: Mutex<Option<Remote>>,
    /// The open explorer tree and its block's key (gui-design D99).
    workspace: Mutex<Option<(u64, Arc<Workspace>)>>,
    /// The other hosts the switcher lists (C58).
    hub: Arc<OnceLock<Hub>>,
    /// The server is on another host: its folders are not this machine's.
    far: bool,
    /// The window has been pointed elsewhere: this state's events end.
    dead: Arc<AtomicBool>,
    /// The retirement of this attachment as a client, which every pane opened
    /// in it carries to its writer gates: a fresh-client attachment retires
    /// the last one's, so its panes ask the server nothing more.
    attach: Mutex<Arc<AtomicBool>>,
    /// What keeps the way to the host open (an ssh forward, a TLS relay).
    _keep: Mutex<Option<Box<dyn std::any::Any + Send>>>,
}

/// The blocks shown and which has the focus.
struct Shown {
    keys: Keys,
    /// The strip's tab keys for the session's windows.
    windows: Keys<WindowId>,
    /// The switcher's keys for the server's sessions.
    sessions: Keys<SessionId>,
    /// The actions menu's keys for the account's other windows (C64).
    peers: Keys<ClientId>,
    /// Each open pane's block connection, kept weakly: the window owns it.
    blocks: HashMap<u64, std::sync::Weak<Block>>,
    focus: Option<u64>,
    /// The server window shown.
    window: Option<WindowId>,
    /// The shown window's tiled blocks: a float or a detached block is
    /// none, and the server takes only a tile to place a block beside.
    tiled: Vec<BlockId>,
}

/// The block a reattached one goes beside: the `focused` block if it is a
/// tile, else the first tile, else none, which the server fills an empty or
/// float-only window for (C42).
fn anchor(tiled: &[BlockId], focused: Option<BlockId>) -> Option<BlockId> {
    focused
        .filter(|b| tiled.contains(b))
        .or_else(|| tiled.first().copied())
}

impl Shown {
    /// Nothing shown yet, every key from `base` on.
    fn at(base: u64) -> Self {
        Self {
            keys: Keys::from(base),
            windows: Keys::from(base),
            sessions: Keys::from(base),
            peers: Keys::from(base),
            blocks: HashMap::new(),
            focus: None,
            window: None,
            tiled: Vec::new(),
        }
    }
}

impl State {
    fn shown(&self) -> MutexGuard<'_, Shown> {
        lock(&self.shown)
    }

    /// What a split or a new window beside `block` runs, and where: in
    /// `block`'s folder when it is known and is one here (the server
    /// refuses any other), else in the start folder.
    fn launch(&self, block: Option<BlockId>) -> Launch {
        // Another host's folders can't be checked here; its server picks.
        let folder = block
            .and_then(|b| lock(&self.folders).get(&b).cloned())
            .filter(|dir| self.far || Path::new(dir).is_dir());
        Launch {
            program: self.shell.clone(),
            cwd: folder.or_else(|| self.cwd.clone()),
            ..Launch::default()
        }
    }

    /// Tells the server the window's focus moved to `block`.
    fn tell_focus(&self, block: BlockId) {
        if self.tells_focus {
            self.send(|req| Message::FocusBlock { req, block });
        }
    }

    /// The clients this window's block connections are.
    fn mine(&self) -> Vec<ClientId> {
        self.open_blocks().iter().map(|b| b.client).collect()
    }

    /// The blocks the window has open.
    fn open_blocks(&self) -> Vec<Arc<Block>> {
        let shown = self.shown();
        shown
            .blocks
            .values()
            .filter_map(std::sync::Weak::upgrade)
            .collect()
    }

    /// Passes the user's `ask` to the events reader.
    fn ask(&self, ask: Ask) {
        // No reader: the window is closing anyway.
        let _ = lock(&self.asks).send(ask);
    }

    /// The server floats blocks and lets this client edit the layout: the
    /// window may move them.
    fn edits_floats(&self) -> bool {
        self.floats && self.edits_layout
    }

    /// A place the window waits on that goes nowhere: tells the window where
    /// its floats are by an answered no-op, so the one dropped there snaps
    /// back instead of staying where it was let go.
    fn floats_told_again(&self, act: &Act) {
        if matches!(act, Act::Place { .. }) {
            self.send(|req| {
                lock(&self.edits).insert(req);
                Message::Sync { req }
            });
        }
    }

    /// Sends a request on the control connection, returning its number;
    /// the events reader skips its answer unless it asked for it.
    fn send(&self, make: impl FnOnce(u64) -> Message) -> u64 {
        let req = self.next.fetch_add(1, Ordering::Relaxed);
        let control = &mut self.control.lock().unwrap_or_else(PoisonError::into_inner);
        // A dead control connection ends the events reader, which closes
        // the window.
        let _ = send_control(control, &make(req));
        req
    }

    /// [`Self::send`] unless `live` says not, judged under the control lock.
    fn send_if(&self, live: impl FnOnce() -> bool, make: impl FnOnce(u64) -> Message) {
        let control = &mut self.control.lock().unwrap_or_else(PoisonError::into_inner);
        if !live() {
            return;
        }
        let req = self.next.fetch_add(1, Ordering::Relaxed);
        let _ = send_control(control, &make(req));
    }

    /// Sends an archive request, `done` answered with its reply (D112).
    fn archive_ask(&self, make: impl FnOnce(u64) -> Option<Message>, done: ListDone) {
        let req = self.next.fetch_add(1, Ordering::Relaxed);
        let Some(message) = make(req) else {
            return done(Err("no window is shown".into()));
        };
        lock(&self.archive_asks).insert(req, done);
        let sent = send_control(
            &mut self.control.lock().unwrap_or_else(PoisonError::into_inner),
            &message,
        );
        if let Err(e) = sent
            && let Some(done) = lock(&self.archive_asks).remove(&req)
        {
            done(Err(e.to_string()));
        }
    }

    /// Hands an archive request's answer to whoever waits for it: a
    /// listing's text, empty text for a replay done, or why it failed.
    fn archive_answer(&self, message: &Message) {
        let (req, answer) = match message {
            Message::Text { req, text } => (*req, Ok(text.clone())),
            Message::Done { req, .. } => (*req, Ok(String::new())),
            Message::Failed { req, reason, .. } => (*req, Err(reason.clone())),
            _ => return,
        };
        if let Some(done) = lock(&self.archive_asks).remove(&req) {
            done(answer);
        }
    }

    /// Answers every waiting archive request with `why`.
    fn fail_archive_asks(&self, why: &str) {
        let waiting: Vec<_> = lock(&self.archive_asks).drain().collect();
        for (_, done) in waiting {
            done(Err(why.into()));
        }
    }

    /// Tells the server the actions this window runs when asked (C44).
    fn tell_actions(&self) {
        if self.acts {
            let actions = action_names().into_iter().map(str::to_owned).collect();
            self.send(|req| Message::SetActions { req, actions });
        }
    }

    /// Sends the request `make` builds, if it builds one.
    fn try_send(&self, make: impl FnOnce(u64) -> Option<Message>) {
        let req = self.next.fetch_add(1, Ordering::Relaxed);
        if let Some(message) = make(req) {
            let control = &mut self.control.lock().unwrap_or_else(PoisonError::into_inner);
            // A dead control connection ends the events reader.
            let _ = send_control(control, &message);
        }
    }

    /// Moves the focus to `key`, its block's lease with it.
    fn focus(&self, key: u64) {
        let mut shown = self.shown();
        shown.focus = Some(key);
        let blocks: Vec<_> = shown
            .blocks
            .iter()
            .filter_map(|(&k, b)| Some((k == key, b.upgrade()?)))
            .inspect(|(wanted, block)| block.want(*wanted))
            .collect();
        // Not under the lock: an ask may wait on a slow server.
        drop(shown);
        for (_, block) in blocks {
            block.apply_wanted();
        }
    }
}

/// `m`'s guard, whether or not a holder panicked: every value here stays
/// whole between statements.
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The server window's blocks, opened on demand by the GUI window.
pub struct MuxSource(Arc<Cell>);

/// The state the window's source runs on, swapped when the user picks a
/// session of another host (C58, gui-design D102).
struct Cell {
    cur: Mutex<Arc<State>>,
    /// What new blocks run, for the state made on another host.
    start: Mutex<Start>,
    /// The newest pick of a session of another host; an older one that
    /// finishes later is dropped.
    latest: AtomicU64,
}

impl Cell {
    fn current(&self) -> Arc<State> {
        Arc::clone(&lock(&self.cur))
    }
}

/// Reaches host `name` and attaches to its `block` for pick `serial`: the
/// state the window moves to, or `None` once a newer pick has begun.
fn reattach(
    cell: &Cell,
    dial: &dyn hub::Dial,
    name: &str,
    block: BlockId,
    serial: u64,
) -> Result<Option<Attached>, String> {
    let stop = rusty_mux_client::stop::Stop::after(hub::PATIENCE);
    let Ok(reached) = dial.reach(name, &stop) else {
        return Err(format!(
            "Check the network and that rusty_mux is running on {name}."
        ));
    };
    // A newer pick finished or began meanwhile: this one is stale.
    if cell.latest.load(Ordering::SeqCst) != serial {
        return Ok(None);
    }
    let start = lock(&cell.start).clone();
    let home = start.hosts.as_ref().and_then(|h| h.current.clone());
    let far = home.as_deref() != Some(name);
    let at = At {
        base: serial << 32,
        far: far.then(|| name.to_owned()),
        keep: Some(reached.keep),
        hub: Arc::clone(&cell.current().hub),
    };
    let attached = attach_at(&reached.socket, Some(block), &start, at)?;
    Ok((cell.latest.load(Ordering::SeqCst) == serial).then_some(attached))
}

/// Begins a pick and gives its serial. Under the cell's lock, so it waits
/// for a publication in progress: a newer pick never begins between an older
/// one's check and the end of its publication.
fn begin(cell: &Cell) -> u64 {
    let _fence = lock(&cell.cur);
    cell.latest.fetch_add(1, Ordering::SeqCst) + 1
}

/// Runs `f` on the window's state only while `serial` is still the newest
/// pick, holding the cell's lock throughout. The check, the swap and every
/// event the window is told are one step, so an older pick's success or
/// failure never lands after a newer one. `None`, with `f` not run, once a
/// newer pick has begun. `f` must not call back into the cell.
fn publish<T>(cell: &Cell, serial: u64, f: impl FnOnce(&mut Arc<State>) -> T) -> Option<T> {
    let mut cur = lock(&cell.cur);
    (cell.latest.load(Ordering::SeqCst) == serial).then(|| f(&mut cur))
}

/// The retirement flag of `st`'s attachment now, for a pane about to open.
fn attachment(st: &State) -> Arc<AtomicBool> {
    Arc::clone(&lock(&st.attach))
}

/// Starts a fresh-client attachment on `st`: the last one's panes are
/// retired, and the next are of a new one. In memory only. Taken under the
/// `shown` lock, the one [`open_on`] publishes under, so an open is admitted
/// before this (and stays in flight, as #2719 documents) or after it and is
/// refused; what it asks of the server is gated by the flag, not by a lock.
fn begin_fresh(st: &State) {
    let _admission = st.shown();
    let mut now = lock(&st.attach);
    now.store(true, Ordering::SeqCst);
    *now = Arc::default();
}

/// Opens pane `key` of the state `st` in the attachment `attached` (from
/// [`attachment`]), the ones the window asked in: a state retired, or an
/// attachment replaced, before or while it connects publishes no pane, and
/// its writer asks the server for no lease. Runs on a worker
/// ([`Source::open_with`]).
fn open_on(
    st: &Arc<State>,
    attached: &Arc<AtomicBool>,
    key: u64,
    cols: u16,
    rows: u16,
) -> std::io::Result<PaneIo> {
    let (block, io) = admit(st, attached, key, cols, rows)?;
    block.apply_owned();
    Ok(io)
}

/// [`open_on`] up to the lease: the pane is published, and its first apply
/// is owned by the caller, who makes it with [`Block::apply_owned`]. The
/// apply is marked under way before the pane is visible, so the window's
/// focus, run in between, records its want and leaves the apply to the
/// opener's thread.
fn admit(
    st: &Arc<State>,
    attached: &Arc<AtomicBool>,
    key: u64,
    cols: u16,
    rows: u16,
) -> std::io::Result<(Arc<Block>, PaneIo)> {
    let gone = || st.dead.load(Ordering::SeqCst) || attached.load(Ordering::SeqCst);
    let retired = || std::io::Error::other("the connection changed before the pane opened");
    let block = st
        .shown()
        .keys
        .id(key)
        .ok_or_else(|| std::io::Error::other(format!("no block has key {key}")))?;
    if gone() {
        return Err(retired());
    }
    let (pane, feed) = Block::open(
        &st.socket,
        Shared {
            takeovers: &st.takeovers,
            retired: attached,
        },
        block,
        (cols, rows),
    )
    .map_err(std::io::Error::other)?;
    let mut shown = st.shown();
    // Retired while it connected: not published; the pane ends as it drops.
    // In memory only under the lock: the lease is asked for after it.
    if gone() {
        return Err(retired());
    }
    shown.blocks.retain(|_, b| b.strong_count() > 0);
    // Owned before it is visible: no other thread can take the first apply.
    pane.0.applying.store(true, Ordering::SeqCst);
    shown.blocks.insert(key, Arc::downgrade(&pane.0));
    // Recorded with the focus, under the lock: a focus change after this
    // sets it again and is the one applied last.
    pane.0.want(shown.focus == Some(key));
    drop(shown);
    let serves_clipboard = pane.0.clipboard;
    // A lease event may have come before the pane was known as this
    // window's: its headers are read again once everything sent so far is
    // answered.
    // Recorded before it is sent: the answer can come back first.
    // Not after the attachment is replaced: it would be sent on a connection
    // taken over since, under its numbering. Checked under the lock the
    // control connection is swapped under.
    st.send_if(
        || !gone(),
        |req| {
            lock(&st.opened).insert(req);
            Message::Sync { req }
        },
    );
    let block = Arc::clone(&pane.0);
    let io = PaneIo {
        writer: Box::new(pane),
        feed: Box::new(feed.into_iter()),
        // The server's own terminal answers the program's queries.
        answers_queries: false,
        serves_clipboard,
    };
    Ok((block, io))
}

/// Marks `old` dead: its reader's output stops at once. In memory only, so
/// it is safe under the cell's lock.
fn retire(old: &State) {
    retire_flag(&old.dead);
    retire_flag(&lock(&old.attach));
}

fn retire_flag(dead: &AtomicBool) {
    dead.store(true, Ordering::SeqCst);
}

/// Ends a retired `old`'s events: wakes a reader parked on the error banner
/// (its own `asks` sender keeps the channel from ever disconnecting), then
/// closes the control link. The link's lock may wait on a stalled write, so
/// this runs outside the cell's lock.
fn hang_up(old: &State) {
    old.ask(Ask::Stop);
    let _ = lock(&old.control).get_ref().shutdown(Shutdown::Both);
}

impl MuxSource {
    /// The state in use now.
    fn s(&self) -> Arc<State> {
        self.0.current()
    }

    /// Opens the explorer tree on pane `key`'s block, replacing any other;
    /// `peek` reads it for listing only, a card peer (gui-design D109).
    fn open_workspace(&self, key: u64, peek: bool) {
        let (Some(block), Some(remote)) = (self.pane(key), lock(&self.s().remote).clone()) else {
            return;
        };
        self.close_workspace();
        let ws = block.holding.attach(
            || {
                let lease = block.lease();
                (lease.held, lease.lost)
            },
            |held, lost| {
                let port = Arc::new(BlockPort {
                    block: Arc::clone(&block),
                    remote,
                    key,
                });
                let answers = Answers {
                    status: block.status && !peek,
                    attributed: block.attributed && !peek,
                };
                let ws = Workspace::open(port, answers, held, lost);
                let follow = Arc::downgrade(&ws);
                let hook: Holding = Box::new(move |held, lost| {
                    if let Some(ws) = follow.upgrade() {
                        ws.lease(held, lost);
                    }
                });
                (ws, hook)
            },
        );
        *lock(&self.s().workspace) = Some((key, ws));
    }

    /// Ends the open explorer tree, if any: its replies show nothing more.
    fn close_workspace(&self) {
        if let Some((key, ws)) = lock(&self.s().workspace).take() {
            ws.close();
            if let Some(block) = self.pane(key) {
                block.holding.detach();
            }
        }
    }

    /// Pane `key`'s block connection, while the window has it open.
    fn pane(&self, key: u64) -> Option<Arc<Block>> {
        self.s()
            .shown()
            .blocks
            .get(&key)
            .and_then(std::sync::Weak::upgrade)
    }

    /// Carries out the user's float `act` on pane `key`'s block (C42,
    /// gui-design D91): the window follows the `FloatsChanged` it causes. A
    /// place the server refuses is told back, so the float snaps to where it is.
    fn float(&self, key: u64, act: Act) {
        let block = self.s().shown().keys.id(key);
        let (true, Some(block)) = (self.s().edits_floats(), block) else {
            return self.s().floats_told_again(&act);
        };
        match act {
            Act::Float(_) => {
                if let Some(at) = floats::first() {
                    self.s().send(|req| Message::PlaceFloat { req, block, at });
                }
            }
            Act::Place { at, .. } => {
                match floats::rect(at) {
                    // Told before it is sent: a refusal can come back before
                    // `send` does, and one not found here would be lost.
                    Some(at) => {
                        self.s().send(|req| {
                            lock(&self.s().edits).insert(req);
                            Message::PlaceFloat { req, block, at }
                        });
                    }
                    None => self.s().floats_told_again(&act),
                }
            }
            Act::Stack { top, .. } => {
                self.s().send(|req| Message::StackFloat { req, block, top });
            }
            _ => {}
        }
    }

    /// Carries out the user's take-over `act` on pane `key`'s block
    /// (gui-design D64, handoff D153).
    fn take(&self, key: u64, act: Act) {
        let block = self
            .s()
            .shown()
            .blocks
            .get(&key)
            .and_then(std::sync::Weak::upgrade);
        let Some(block) = block else {
            return;
        };
        block.update(|lease, send| match act {
            Act::TakeOver(_) => lease.take_over(send),
            Act::CancelAsk(_) => lease.cancel_ask(),
            Act::GiveBack(_) => lease.give_back(send),
            _ => {}
        });
    }
}

impl Source for MuxSource {
    fn keymap(&self) -> Option<Box<dyn rusty_term::gui::keymap::KeyRouter>> {
        crate::router::Router::load().map(|r| Box::new(r) as _)
    }

    fn open(&self, key: u64, cols: u16, rows: u16) -> std::io::Result<PaneIo> {
        let st = self.s();
        let attached = attachment(&st);
        open_on(&st, &attached, key, cols, rows)
    }

    /// Opens on a thread of its own: a server slow to answer the handshake
    /// (up to [`HANDSHAKE`]) must not hold the window's event loop.
    fn open_with(&self, key: u64, cols: u16, rows: u16, done: OpenDone) {
        // The state the window asked in, taken now: a host picked while the
        // worker waits must not be opened on under the old key.
        let st = self.s();
        let attached = attachment(&st);
        let done = Arc::new(Mutex::new(Some(done)));
        let worker = Arc::clone(&done);
        let spawned = std::thread::Builder::new()
            .name(format!("mux-open-{key}"))
            .spawn(move || {
                let opened = open_on(&st, &attached, key, cols, rows);
                if let Some(done) = lock(&worker).take() {
                    done(opened);
                }
            });
        if let Err(e) = spawned
            && let Some(done) = lock(&done).take()
        {
            done(Err(e));
        }
    }

    fn floating(&self) -> bool {
        self.s().floats
    }

    fn lists(&self, key: u64) -> bool {
        self.pane(key).is_some_and(|b| b.lists)
    }

    fn list_dir(&self, key: u64, path: Option<String>, done: ListDone) {
        match self.pane(key) {
            Some(block) => block.list_dir(path, done),
            None => done(Err("the block is not open".into())),
        }
    }

    fn archives(&self) -> bool {
        self.s().archives
    }

    fn pairs(&self) -> bool {
        self.s().pair.is_some()
    }

    fn pair_consent(&self, principal: &str) -> Result<String, String> {
        use rusty_mux_client::pair::{consent, principal_ok};
        match principal_ok(principal) {
            true => Ok(consent(principal)),
            false => Err("use ts:LOGIN or ts-node:NAME, with no spaces".into()),
        }
    }

    /// Runs ctl on its own thread, since it waits on the pairing file (or
    /// on ssh); the token is in the answer only and is never logged.
    fn pair(&self, principal: String, done: ListDone) {
        let Some(settings) = self.s().pair.clone() else {
            return done(Err("pairing is not set up: set RUSTY_MUX_PAIR_FILE".into()));
        };
        let slot = Arc::new(Mutex::new(Some(done)));
        let worker = Arc::clone(&slot);
        let spawned = std::thread::Builder::new()
            .name("rusty-mux-pair".into())
            .spawn(move || {
                let made = settings.mint(&principal).map(|lines| lines.join("\n"));
                if let Some(done) = lock(&worker).take() {
                    done(made);
                }
            });
        if let (Err(e), Some(done)) = (spawned, lock(&slot).take()) {
            done(Err(format!("pair: {e}")));
        }
    }

    fn archive_list(&self, done: ListDone) {
        self.s().archive_ask(
            |req| {
                Some(Message::ArchiveList {
                    req,
                    card: None,
                    before: None,
                })
            },
            done,
        );
    }

    /// Opens the replay in the window shown, at the first block's size;
    /// the server sizes it to its tile once the window lays it out.
    fn archive_replay(&self, id: String, done: ListDone) {
        let window = self.s().shown().window;
        let size = Size::new(FIRST_SIZE.0, FIRST_SIZE.1).ok();
        self.s().archive_ask(
            |req| {
                Some(Message::ArchiveReplay {
                    req,
                    window: window?,
                    size: size?,
                    id,
                })
            },
            done,
        );
    }

    fn explores(&self, key: u64) -> Explore {
        match self.pane(key) {
            Some(b) if b.workspace && b.status => Explore::Marked,
            Some(b) if b.workspace => Explore::Tree,
            _ => Explore::No,
        }
    }

    fn explore(&self, key: u64, ask: Explored) {
        match ask {
            Explored::Open => self.open_workspace(key, false),
            Explored::Peek => self.open_workspace(key, true),
            Explored::Close => self.close_workspace(),
            Explored::Do(intent) => {
                let open = lock(&self.s().workspace).clone();
                if let Some((_, ws)) = open.filter(|(k, _)| *k == key) {
                    ws.intent(intent);
                }
            }
        }
    }

    fn forwards(&self, key: u64) -> bool {
        self.pane(key).is_some_and(|b| b.forwards)
    }

    /// The server's socket as an absolute path, pinned when this
    /// client attached (every connection goes to it), so a socket later
    /// retargeted never renames the host an open pane reaches: what a saved
    /// forward trust belongs to.
    fn host_id(&self, key: u64) -> Option<String> {
        self.pane(key)?;
        self.s().host.clone()
    }

    fn uploads(&self, key: u64) -> bool {
        self.pane(key).is_some_and(|b| b.uploads)
    }

    fn upload(
        &self,
        key: u64,
        path: std::path::PathBuf,
        progress: UploadProgress,
        done: UploadDone,
    ) {
        match self.pane(key) {
            Some(block) => block.upload(path, progress, done),
            None => done(Err("the block is not open".into())),
        }
    }

    fn reruns(&self, key: u64) -> bool {
        self.pane(key).is_some_and(|b| b.reruns)
    }

    /// Needs the lease, as the server does; the server refuses a block
    /// whose program still runs. A refusal leaves the lease as it was.
    fn rerun(&self, key: u64, done: RerunDone) {
        let Some(block) = self.pane(key) else {
            return done(Err("the block is gone".into()));
        };
        if !block.lease().held {
            return done(Err(
                "Another client holds this block's input; take it over to re-run.".into(),
            ));
        }
        block.call(
            "terminal.rerun",
            Vec::new(),
            Box::new(move |answer| done(answer.map(drop))),
        );
    }

    fn downloads(&self, key: u64) -> bool {
        self.pane(key).is_some_and(|b| b.downloads)
    }

    fn download(&self, key: u64, path: String, done: DownloadDone) {
        self.download_with_progress(key, path, Box::new(|_, _| {}), done);
    }

    fn download_with_progress(
        &self,
        key: u64,
        path: String,
        progress: DownloadProgress,
        done: DownloadDone,
    ) {
        match self.pane(key) {
            Some(block) => block.download(path, progress, done),
            None => done(Err("the block is not open".into())),
        }
    }

    fn forwarded_port(&self, key: u64, port: u16) -> Option<Bound> {
        let block = self.pane(key)?;
        let forwarder = lock(&block.forwarder);
        let run = forwarder.as_ref()?;
        let local = *run.ports.get(&port)?;
        Some(Bound { local, run: run.id })
    }

    fn forward(&self, key: u64, port: u16, done: ForwardDone) {
        match self.pane(key) {
            Some(block) => block.forward(port, done),
            None => done(Err("the block is not open".into())),
        }
    }

    fn focus(&self, key: u64) {
        let block = self.s().shown().keys.id(key);
        if let Some(block) = block {
            self.s().tell_focus(block);
            self.s().focus(key);
        }
    }

    /// Makes window `key` the session's active one; the window follows
    /// when the server says so, as it does for another client's pick.
    fn select(&self, key: u64) {
        let window = self.s().shown().windows.id(key);
        if let (Some(window), true) = (window, self.s().selects) {
            self.s().send(|req| Message::SelectWindow { req, window });
        }
    }

    /// Sends a layout change (handoff D104); the window follows the
    /// `LayoutChanged` it causes. A pane not shown is left alone.
    fn act(&self, act: Act) {
        if let Act::TakeOver(key) | Act::CancelAsk(key) | Act::GiveBack(key) = act {
            return self.take(key, act);
        }
        if let Act::Float(key) | Act::Place { key, .. } | Act::Stack { key, .. } = act {
            return self.float(key, act);
        }
        let (block, window, focused, tiled) = {
            let st = self.s();
            let shown = st.shown();
            let key = match act {
                Act::Split { key, .. } | Act::Zoom(key) | Act::Close(key) | Act::Reattach(key) => {
                    Some(key)
                }
                Act::Unzoom
                | Act::TakeOver(_)
                | Act::CancelAsk(_)
                | Act::GiveBack(_)
                | Act::Float(_)
                | Act::Place { .. }
                | Act::Stack { .. } => None,
            };
            let focused = shown.focus.and_then(|k| shown.keys.id(k));
            (
                key.and_then(|k| shown.keys.id(k)),
                shown.window,
                focused,
                shown.tiled.clone(),
            )
        };
        self.s().try_send(|req| match act {
            Act::Split { dir, .. } => block.map(|block| Message::Split {
                req,
                block,
                side: match dir {
                    Dir::Vertical => Side::Right,
                    Dir::Horizontal => Side::Down,
                },
                launch: self.s().launch(Some(block)),
            }),
            Act::Zoom(_) => block.map(|block| Message::Zoom { req, block }),
            Act::Close(_) => block.map(|block| Message::CloseBlock { req, block }),
            Act::Unzoom => window.map(|window| Message::Unzoom { req, window }),
            // Beside the focused tile, else the first; the server fills an
            // empty window.
            Act::Reattach(_) => block.map(|block| Message::MoveBlock {
                req,
                block,
                beside: anchor(&tiled, focused),
                side: Side::Right,
            }),
            Act::TakeOver(_)
            | Act::CancelAsk(_)
            | Act::GiveBack(_)
            | Act::Float(_)
            | Act::Place { .. }
            | Act::Stack { .. } => None,
        });
    }

    /// Shows session `key` (handoff D109): the events reader re-points the
    /// window at it, woken by the answer to a List sent here. No
    /// `SelectWindow`: the pick changes only what this client shows.
    fn switch(&self, key: u64) {
        let Some(session) = self.s().shown().sessions.id(key) else {
            return;
        };
        *lock(&self.s().switch) = Some(session);
        self.s().send(|req| Message::List { req });
    }

    fn switch_on(&self, host: u64, key: u64) {
        let now = self.s();
        let Some(hub) = now.hub.get() else {
            return;
        };
        let Some((name, listed)) = hub.pick(host, key) else {
            return;
        };
        let Some(block) = listed.block else {
            return;
        };
        let (cell, dial) = (Arc::clone(&self.0), hub.dial());
        let serial = begin(&cell);
        // Off the window's loop, and bounded here: resolving a host may
        // block where no deadline reaches (the TLS relay).
        std::thread::spawn(move || {
            let shown = format!("{} on {name}", listed.name);
            let told = |why: String| {
                publish(&cell, serial, |cur| {
                    if let Some(remote) = lock(&cur.remote).clone() {
                        remote.notice(Some(Notice {
                            title: format!("Can't show {shown}"),
                            detail: why,
                        }));
                    }
                });
            };
            let attached = match reattach(&cell, dial.as_ref(), &name, block, serial) {
                Ok(Some(attached)) => attached,
                Ok(None) => return,
                Err(why) => return told(why),
            };
            let new = attached.source.0.current();
            let left = publish(&cell, serial, |cur| {
                let remote = lock(&cur.remote).clone()?;
                let old = std::mem::replace(cur, new);
                retire(&old);
                if let Some(hub) = old.hub.get() {
                    hub.show(Some(name));
                }
                remote.layout(Some(attached.first), Vec::new());
                remote.focus(attached.focus);
                attached.events.follow(remote);
                Some(old)
            });
            if let Some(Some(old)) = left {
                hang_up(&old);
            }
        });
    }

    fn switcher(&self, open: bool) {
        if let Some(hub) = self.s().hub.get() {
            hub.switcher(open);
        }
    }

    fn retry_host(&self, host: u64) {
        if let Some(hub) = self.s().hub.get() {
            hub.retry(host);
        }
    }

    fn retry(&self) {
        self.s().ask(Ask::Retry);
    }

    fn stop(&self) {
        self.s().ask(Ask::Stop);
    }

    /// Asks the other windows to show session `key` (C64).
    fn show_in(&self, key: u64, to: Show) -> bool {
        if !self.s().shows {
            return false;
        }
        let (session, to) = {
            let st = self.s();
            let shown = st.shown();
            let to = match to {
                Show::All => Some(ShowTo::Others),
                Show::Window(peer) => shown.peers.id(peer).map(ShowTo::Client),
            };
            (shown.sessions.id(key), to)
        };
        let (Some(session), Some(to)) = (session, to) else {
            return false;
        };
        self.s()
            .send(|req| Message::ShowSession { req, session, to });
        true
    }

    /// Opens session `key` in a window of its own: another `wheelhouse`
    /// on that session's first block (C64).
    fn open_window(&self, key: u64) -> bool {
        let Some(session) = self.s().shown().sessions.id(key) else {
            return false;
        };
        let socket = self.s().socket.clone();
        std::thread::Builder::new()
            .name("mux-open-window".into())
            .spawn(move || {
                if let Err(e) = open_session_window(&socket, session) {
                    eprintln!("wheelhouse: open in new window: {e}");
                }
            })
            .map_err(|e| eprintln!("wheelhouse: open in new window: {e}"))
            .is_ok()
    }

    /// Creates a window with one block and selects it, on a connection of
    /// its own so the UI never waits for the server.
    fn new_window(&self) {
        let (socket, session) = (self.s().socket.clone(), *lock(&self.s().session));
        let focused = {
            let st = self.s();
            let shown = st.shown();
            shown.focus.and_then(|k| shown.keys.id(k))
        };
        let launch = self.s().launch(focused);
        let spawned = std::thread::Builder::new()
            .name("mux-new-window".into())
            .spawn(move || {
                if let Err(e) = create_window(&socket, session, launch) {
                    eprintln!("wheelhouse: new window: {e}");
                }
            });
        if let Err(e) = spawned {
            eprintln!("wheelhouse: new window: {e}");
        }
    }
}

/// Starts a `wheelhouse` on the first block of `session`'s first window
/// (C64), with the options this one runs with.
fn open_session_window(socket: &Path, session: SessionId) -> Result<(), String> {
    let stream = connect(socket)?;
    let mut conn = Conn::new(stream);
    conn.send(&Message::Hello {
        lazy_images: false,
        version: Some(rusty_mux_proto::VERSION.into()),
        features: Features::CHECKPOINT_V6.union(Features::INSPECT),
        resume: None,
        takeover: None,
    })
    .map_err(|e| e.to_string())?;
    let mut req = Requests {
        conn: &mut conn,
        next: 1,
        by: Some(Instant::now() + HANDSHAKE),
        cancel: &NEVER,
    };
    req.welcome()?;
    let entries = req.call(|req| Message::List { req })?;
    let block = first_block(&entries, session).ok_or("the session has no block to show")?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    std::process::Command::new(exe)
        .args(forwarded(std::env::args_os().skip(1)))
        .arg(socket)
        .arg(block.to_string())
        .spawn()
        .map(|mut child| {
            // Reaped when it ends, so it never lingers as a zombie.
            std::thread::spawn(move || child.wait());
        })
        .map_err(|e| e.to_string())
}

/// A laid-out block of `session` to show: the active window's first, else the
/// first window with one, in the order listed. A detached block is not one:
/// its window has no layout (a server that can ask for this always sends it).
/// Nor is a float: the new window does not ask for floats (C42), so a session
/// with only floating blocks has none to show, and the ask is refused.
fn first_block(entries: &[Message], session: SessionId) -> Option<BlockId> {
    let entries = || {
        entries.iter().filter_map(|m| match m {
            Message::Entry { entry, .. } => Some(entry),
            _ => None,
        })
    };
    let active = entries().find_map(|e| match e {
        Entry::Session {
            session: s, active, ..
        } if *s == session => *active,
        _ => None,
    });
    let windows = entries().filter_map(|e| match e {
        Entry::Window {
            window, session: s, ..
        } if *s == session => Some(*window),
        _ => None,
    });
    let in_window = |window: WindowId| {
        entries().find_map(|e| match e {
            Entry::Window {
                window: w,
                layout: Some(layout),
                ..
            } if *w == window => layout.blocks().first().copied(),
            _ => None,
        })
    };
    active.into_iter().chain(windows).find_map(in_window)
}

/// The options a new window runs with, as this one was started: the
/// renderer, the config file and the profile.
fn forwarded(args: impl Iterator<Item = std::ffi::OsString>) -> Vec<std::ffi::OsString> {
    let mut out = Vec::new();
    let mut args = args;
    while let Some(arg) = args.next() {
        let Some(text) = arg.to_str() else {
            continue;
        };
        match text {
            "--" => break,
            "--gpu" => out.push(arg),
            // Options this window keeps to itself still take their value.
            "--cwd" => {
                args.next();
            }
            "--config" | "--profile" => {
                out.push(arg);
                out.extend(args.next());
            }
            _ if text.starts_with("--config=") || text.starts_with("--profile=") => out.push(arg),
            _ => {}
        }
    }
    out
}

/// Creates a window in `session` with one block, and makes it active.
/// The connection asks for no takeover, so the server forgets it at once;
/// the handshake needs checkpoints.
fn create_window(socket: &Path, session: SessionId, launch: Launch) -> Result<(), String> {
    let stream = connect(socket)?;
    let mut conn = Conn::new(stream);
    conn.send(&Message::Hello {
        lazy_images: false,
        version: Some(rusty_mux_proto::VERSION.into()),
        features: Features::CHECKPOINT_V6
            .union(Features::ACTIVE_WINDOW)
            .union(Features::LAUNCH),
        resume: None,
        takeover: None,
    })
    .map_err(|e| e.to_string())?;
    let mut req = Requests {
        conn: &mut conn,
        next: 1,
        by: Some(Instant::now() + HANDSHAKE),
        cancel: &NEVER,
    };
    req.welcome()?;
    let window = WindowId::from_uuid(req.create_id(|req| Message::CreateWindow {
        req,
        session,
        name: String::new(),
    })?);
    let size = Size::new(FIRST_SIZE.0, FIRST_SIZE.1).map_err(|e| e.to_string())?;
    req.create_id(|req| Message::CreateBlock {
        req,
        window,
        size,
        launch,
    })?;
    req.call(|req| Message::SelectWindow { req, window })?;
    Ok(())
}

/// What the control connection tells the window.
#[derive(Debug, Clone, PartialEq)]
pub enum Out {
    /// Show this layout with these floats over it, back to front; `None`
    /// closes the window, and comes last.
    Layout(Option<Tree>, Vec<Pane>),
    /// Only the floats changed (C42): every float of the shown window.
    Floats(Vec<Pane>),
    /// Another client moved the focus to this pane.
    Focus(u64),
    /// Show this pane alone, or every pane with `None`; follows the
    /// layout it applies to.
    Zoom(Option<u64>),
    /// Show no pane: every block of the window is detached.
    Empty,
    /// The session changed, for the top strip.
    Session(Session),
    /// What the shown blocks' headers say, by pane key.
    Blocks(Vec<(u64, BlockInfo)>),
    /// How the connection to the server stands (gui-design D62).
    Link(Link),
    /// The info notice for the banner, `None` for none (gui-design D63).
    Notice(Option<Notice>),
    /// The shown session, named, ended while the connection was away:
    /// show no block until another is picked (handoff D114).
    Ended(String),
    /// Another window, named, asked this one to show the session with this
    /// key (C64).
    Shown(u64, String),
    /// Another client asked this window to run the action with this name
    /// (C44).
    Action(String),
}

/// Why the events reader stopped following the session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stop {
    /// The control connection ended.
    Lost,
    /// The session is gone: the window closes.
    Gone,
    /// The window is gone.
    Closed,
}

/// The control connection's events for the window.
pub struct Events {
    state: Arc<State>,
    conn: Conn<UnixStream>,
    model: Model,
    headers: Headers,
    /// How to take the control connection's client over, while the
    /// server keeps it.
    me: Option<Takeover>,
    asks: Inbox<Ask>,
    /// What the server lacks of what this client asked for, said once per
    /// connection (C36).
    older: Option<Older>,
}

impl Events {
    /// Follows the session on a thread of its own, telling `remote`; the
    /// session's end, or the connection's, closes the window.
    pub fn follow(self, remote: Remote) {
        *lock(&self.state.remote) = Some(remote.clone());
        let state = Arc::clone(&self.state);
        std::thread::spawn(move || {
            self.run(|out| match out {
                // The window was pointed at another server (C58).
                _ if state.dead.load(Ordering::Acquire) => false,
                Out::Layout(t, floats) => remote.layout(t, floats),
                Out::Floats(floats) => remote.floats(floats),
                Out::Focus(k) => remote.focus(k),
                Out::Zoom(k) => remote.zoom(k),
                Out::Empty => remote.empty(),
                Out::Session(s) => remote.session(s),
                Out::Blocks(b) => remote.blocks(b),
                Out::Link(l) => remote.link(l),
                Out::Notice(n) => remote.notice(n),
                Out::Ended(name) => remote.ended(name),
                Out::Shown(key, by) => remote.shown(key, by),
                Out::Action(name) => remote.run_action(name),
            })
        });
    }

    /// Follows the session until it ends or `out` says `false`, bringing
    /// the connection back when it ends. The session goes out first, then
    /// every change.
    pub fn run(mut self, mut out: impl FnMut(Out) -> bool) {
        self.state.tell_actions();
        if !(out(Out::Session(self.session()))
            && out(Out::Floats(self.floats()))
            && out(Out::Zoom(self.zoomed()))
            && out(Out::Notice(self.notice())))
        {
            return;
        }
        let stop = loop {
            let stop = match self.follow_session(&mut out) {
                Stop::Lost => self.reconnect(&mut out),
                stop => Some(stop),
            };
            if let Some(stop) = stop {
                break stop;
            }
        };
        if stop == Stop::Gone {
            out(Out::Layout(None, Vec::new()));
        }
    }

    /// Follows the session until the connection or the session ends, or
    /// `out` says `false`.
    fn follow_session(&mut self, out: &mut impl FnMut(Out) -> bool) -> Stop {
        // Lists sent for a new block, by request, with the blocks they cover.
        let mut relists: HashMap<u64, Vec<BlockId>> = HashMap::new();
        while let Ok(message) = self.conn.recv() {
            if !self.headed(&message, out) {
                return Stop::Closed;
            }
            if let Message::SessionShown { session, by } = &message {
                let key = self.state.shown().sessions.key(*session);
                if !out(Out::Shown(key, self.model.window_name(*by))) {
                    return Stop::Closed;
                }
            }
            if let Message::ActionRun { action, .. } = &message
                && self.state.acts
                && !out(Out::Action(action.clone()))
            {
                return Stop::Closed;
            }
            // A sync that fails is answered too, and forgotten.
            if let Message::Failed { req, .. } = &message {
                lock(&self.state.opened).remove(req);
            }
            self.state.archive_answer(&message);
            if let Message::Done { req, .. } = &message
                && lock(&self.state.opened).remove(req)
                && !out(Out::Blocks(self.blocks()))
            {
                return Stop::Closed;
            }
            // A place the window waits on is answered with where its floats
            // are: a refusal, or an answer with no change to follow, leaves
            // the one dropped there where the server has it (D91).
            if let Message::Failed { req, .. } | Message::Done { req, .. } = &message
                && lock(&self.state.edits).remove(req)
                && !out(Out::Floats(self.floats()))
            {
                return Stop::Closed;
            }
            // The entries of a List come before its Done: every block it
            // covered has had its `Entry::Agent`, if any (D97).
            if let Message::Done { req, .. } = &message
                && let Some(ids) = relists.remove(req)
                && self.model.settle_listed(&ids)
                && !out(Out::Session(self.session()))
            {
                // The strip's tiles drop their agent flag.
                return Stop::Closed;
            }
            let change = match &message {
                Message::Event { event, .. } => self.model.apply(event),
                Message::Entry { entry, .. } => self.model.take(entry),
                _ => Change::None,
            };
            if !self.switched(out) {
                return Stop::Closed;
            }
            if let Message::Event {
                event:
                    Event::WindowCreated { .. }
                    | Event::SessionCreated { .. }
                    | Event::ClientConnected { .. }
                    | Event::BlockCreated { .. },
                ..
            } = message
            {
                // Its name, what a client can do, or who works a new block
                // (the overview's `Entry::Agent`, D97) comes with its entry.
                let ids = self.model.block_ids();
                let req = self.state.send(|req| Message::List { req });
                relists.insert(req, ids);
            }
            if matches!(change, Change::Layout | Change::Shown) {
                self.state.shown().window = Some(self.model.shown());
            }
            if matches!(change, Change::Layout | Change::Shown | Change::Strip) {
                self.follow_blocks();
            }
            let go_on = match change {
                Change::None => true,
                Change::Strip => out(Out::Session(self.session())),
                Change::Holders => out(Out::Blocks(self.blocks())),
                // The strip follows: a block that goes between a tile, a float
                // and the detached list changes its thumbnail and that list.
                Change::Floats => {
                    out(Out::Floats(self.floats())) && out(Out::Session(self.session()))
                }
                // The strip follows: the thumbnail and detached blocks.
                Change::Layout => self.layout(out) && out(Out::Session(self.session())),
                Change::Focus(block) => {
                    let key = self.state.shown().keys.key(block);
                    self.state.focus(key);
                    out(Out::Focus(key))
                }
                Change::Shown => {
                    self.layout(out) && self.focus_shown(out) && out(Out::Session(self.session()))
                }
                Change::Emptied(window) => {
                    self.state.send(|req| Message::SelectWindow { req, window });
                    out(Out::Session(self.session()))
                }
                Change::Gone => return Stop::Gone,
            };
            if !go_on {
                return Stop::Closed;
            }
        }
        self.state
            .fail_archive_asks("the connection to the server was lost");
        Stop::Lost
    }

    /// Brings the lost control connection back (handoff D110, D113):
    /// inside the grace it takes the clients over on the TUI's schedule,
    /// at once on "Retry now"; past it, after "Stop trying" or once the
    /// server let the client go, it waits for "Retry". `None` once back.
    fn reconnect(&mut self, out: &mut impl FnMut(Out) -> bool) -> Option<Stop> {
        // Asks from before the loss were for another one.
        while self.asks.try_recv().is_ok() {}
        let lost = Instant::now();
        let mut tries = 0;
        let mut at = lost;
        while self.me.is_some() {
            let left = GRACE.saturating_sub(lost.elapsed());
            if left.is_zero() {
                break;
            }
            let secs = left.as_secs() + u64::from(left.subsec_nanos() > 0);
            let link = |trying| {
                Out::Link(Link::Reconnecting {
                    left: secs as u32,
                    trying,
                })
            };
            if !out(link(false)) {
                return Some(Stop::Closed);
            }
            // Wake as the countdown ticks, or for the next try.
            let tick = left.saturating_sub(Duration::from_secs(secs - 1));
            let wait = at.saturating_duration_since(Instant::now()).min(tick);
            match self.asks.recv_timeout(wait) {
                Ok(Ask::Retry) => at = Instant::now(),
                Ok(Ask::Stop) => break,
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Some(Stop::Closed),
            }
            if Instant::now() < at {
                continue;
            }
            if !out(link(true)) {
                return Some(Stop::Closed);
            }
            match self.take_over() {
                Ok(()) => return self.back(true, out),
                Err(Missed::Dropped) => self.me = None,
                Err(Missed::Retry(_)) => {}
                Err(Missed::Broken(_, me)) => self.me = Some(me),
            }
            tries += 1;
            at = Instant::now() + backoff(tries);
        }
        self.down(out)
    }

    /// The error banner: waits for "Retry", which takes the clients over
    /// while the server may keep them, else attaches anew (D113).
    fn down(&mut self, out: &mut impl FnMut(Out) -> bool) -> Option<Stop> {
        loop {
            if !out(Out::Link(Link::Down { trying: false })) {
                return Some(Stop::Closed);
            }
            match self.asks.recv() {
                Ok(Ask::Retry) => {}
                Ok(Ask::Stop) => continue,
                Err(_) => return Some(Stop::Closed),
            }
            if !out(Out::Link(Link::Down { trying: true })) {
                return Some(Stop::Closed);
            }
            if self.me.is_some() {
                match self.take_over() {
                    Ok(()) => return self.back(true, out),
                    Err(Missed::Dropped) => self.me = None,
                    Err(Missed::Retry(_)) => continue,
                    Err(Missed::Broken(_, me)) => {
                        self.me = Some(me);
                        continue;
                    }
                }
            }
            match self.attach_anew() {
                Ok(()) => return self.back(false, out),
                Err(why) => eprintln!("wheelhouse: reconnecting: {why}"),
            }
        }
    }

    /// Takes this client and its open blocks' clients over on a fresh
    /// connection (handoff D111), hands each block its connection back
    /// and reads the session again. `Some(Gone)` when the session ended
    /// meanwhile.
    fn take_over(&mut self) -> Result<(), Missed> {
        let me = self.me.ok_or(Missed::Dropped)?;
        let takeovers = Arc::clone(&self.state.takeovers);
        let _one = lock(&takeovers);
        // Retired while this waited for the lock: nothing is asked of the
        // server.
        if self.state.dead.load(Ordering::Acquire) {
            return Err(Missed::Dropped);
        }
        let blocks: Vec<(Arc<Block>, Takeover)> = self
            .state
            .open_blocks()
            .into_iter()
            .filter_map(|b| {
                let token = b.takeover()?;
                Some((b, token))
            })
            .collect();
        let plan = Plan {
            me,
            next: self.state.next.load(Ordering::Relaxed),
            window: None,
            resumes: blocks.iter().map(|(b, t)| (b.block, *t)).collect(),
        };
        // Retiring cancels the handshakes in flight; a client already taken
        // over stays so on the server, and is hung up on here.
        let mut back = take_over_with(
            self.state.socket.clone(),
            plan,
            GUI,
            BLOCK,
            &self.state.dead,
        )?;
        let mut req = Requests {
            conn: &mut back.conn,
            next: back.next,
            by: Some(Instant::now() + HANDSHAKE),
            cancel: &self.state.dead,
        };
        let entries = req
            .call(|req| Message::List { req })
            .map_err(|why| Missed::Broken(why, back.me))?;
        let next = req.next;
        if self.state.dead.load(Ordering::Acquire) {
            return Err(Missed::Dropped);
        }
        for ((block, _), opened) in blocks.iter().zip(back.panes) {
            block.revive(opened);
        }
        self.install((back.conn, back.writer), Some(back.me), next, &entries);
        Ok(())
    }

    /// Attaches anew, as a new client: the window opens its blocks again,
    /// their leases from before released (D113).
    fn attach_anew(&mut self) -> Result<(), String> {
        let (stream, mut conn) = hello(&self.state.socket)?;
        let mut req = Requests {
            conn: &mut conn,
            next: 1,
            by: Some(Instant::now() + HANDSHAKE),
            cancel: &NEVER,
        };
        let Welcomed {
            takeover,
            features,
            version,
            client,
            ..
        } = req.welcome()?;
        // A new connection, perhaps to an upgraded server: told afresh.
        self.older = Older::check(GUI, features, version.as_deref());
        let entries = req.call(|req| Message::List { req })?;
        let next = req.next;
        let writer = Conn::new(clone(&stream)?);
        // Before the layout that follows: panes asked for earlier are stale.
        begin_fresh(&self.state);
        self.install((conn, writer), takeover, next, &entries);
        // A new client: the old one is no window of this one.
        self.model.set_me(client);
        Ok(())
    }

    /// Follows the session on the connection `(conn, writer)` from now,
    /// as its List `entries` say, the shown session ended if they lack it
    /// (handoff D114).
    fn install(
        &mut self,
        (conn, writer): (Conn<UnixStream>, Conn<UnixStream>),
        me: Option<Takeover>,
        next: u64,
        entries: &[Message],
    ) {
        self.model = self.model.relisted(entries);
        self.conn = conn;
        self.me = me;
        bound_control(writer.get_ref());
        *lock(&self.state.control) = writer;
        self.state.next.store(next, Ordering::Relaxed);
        *lock(&self.state.session) = self.model.session_id();
        self.state.shown().window = Some(self.model.shown());
        self.headers = Headers::default();
        self.follow_blocks();
        self.take_headers(entries);
    }

    /// Says the connection is back, `kept` when its clients were taken
    /// over, then shows the session as it is now, or that it ended while
    /// the connection was away (gui-design D62, handoff D114).
    fn back(&mut self, kept: bool, out: &mut impl FnMut(Out) -> bool) -> Option<Stop> {
        if let Some(name) = self.model.ended() {
            let told = out(Out::Link(Link::Up))
                && (kept || out(Out::Notice(self.notice())))
                && out(Out::Ended(name.to_owned()))
                && out(Out::Session(self.session()));
            return (!told).then_some(Stop::Closed);
        }
        // A new client has told the server nothing yet.
        if !kept {
            self.state.tell_actions();
        }
        let shown = out(Out::Link(Link::Back { kept }))
            && (kept || out(Out::Notice(self.notice())))
            && self.layout(out)
            && self.focus_shown(out)
            && out(Out::Session(self.session()))
            && out(Out::Blocks(self.blocks()));
        (!shown).then_some(Stop::Closed)
    }

    /// Takes what a List's `entries` say of the blocks' headers.
    fn take_headers(&mut self, entries: &[Message]) {
        for m in entries {
            if let Message::Entry { entry, .. } = m {
                self.headers.take(entry);
            }
        }
    }

    /// Shows the session the user picked, if any: its window's layout,
    /// focus and strip, as when another window is shown. `false` once the
    /// window is gone.
    fn switched(&mut self, out: &mut impl FnMut(Out) -> bool) -> bool {
        let Some(session) = lock(&self.state.switch).take() else {
            return true;
        };
        if !self.model.switch(session) {
            return true;
        }
        *lock(&self.state.session) = session;
        self.state.shown().window = Some(self.model.shown());
        self.follow_blocks();
        self.layout(out) && self.focus_shown(out) && out(Out::Session(self.session()))
    }

    /// Follows the session's blocks for their headers and thumbnails:
    /// reads what is not known of new ones, and their lease holders from a
    /// List.
    fn follow_blocks(&mut self) {
        if !self.state.calls_blocks {
            return;
        }
        let calls = self.headers.track(&self.model.session_blocks());
        if calls.is_empty() {
            return;
        }
        for (block, call) in calls {
            self.ask(block, call);
        }
        self.state.send(|req| Message::List { req });
    }

    fn ask(&mut self, block: BlockId, call: Call) {
        let req = self.state.send(|req| Message::BlockCall {
            req,
            block,
            method: call.method().into(),
            args: Vec::new(),
        });
        self.headers.asked(req, block, call);
    }

    /// Takes what `message` says of the headers, and sends them when they
    /// changed; `false` once the window is gone.
    fn headed(&mut self, message: &Message, out: &mut impl FnMut(Out) -> bool) -> bool {
        let changed = match message {
            Message::Text { req, text } if self.headers.owns(*req) => {
                self.headers.answer(*req, Some(text))
            }
            Message::Failed { req, .. } if self.headers.owns(*req) => {
                self.headers.answer(*req, None)
            }
            Message::Entry { entry, .. } => self.headers.take(entry),
            Message::Event { event, .. } => match self.headers.apply(event) {
                Effect::None => false,
                Effect::Changed => true,
                Effect::Ask(block, call) => {
                    self.ask(block, call);
                    false
                }
            },
            _ => false,
        };
        if changed {
            *lock(&self.state.folders) = self.headers.folders();
        }
        !changed || out(Out::Blocks(self.blocks()))
    }

    /// What the shown blocks' headers say.
    fn blocks(&self) -> Vec<(u64, BlockInfo)> {
        let mine = self.state.mine();
        let keys = &mut self.state.shown().keys;
        self.headers
            .infos(keys, &mine, |c| self.model.client_name(c))
    }

    /// The banner's notice for a server older than this client.
    fn notice(&self) -> Option<Notice> {
        let older = self.older.as_ref()?;
        let host = self.session().host;
        Some(Notice {
            title: older.title(&host),
            detail: older.detail(),
        })
    }

    /// The session as the strip shows it.
    fn session(&self) -> Session {
        let shown = &mut *self.state.shown();
        let mut session = self.model.session(&mut StripKeys {
            peers: &mut shown.peers,
            sessions: &mut shown.sessions,
            windows: &mut shown.windows,
            blocks: &mut shown.keys,
        });
        session.hosts = self.state.hub.get().map(Hub::groups).unwrap_or_default();
        session.local &= !self.state.far;
        if self.state.edits_layout {
            session.detached = self
                .model
                .detached()
                .into_iter()
                .map(|d| Detached {
                    key: shown.keys.key(d.block),
                    name: Some(d.name)
                        .filter(|n| !n.is_empty())
                        .or_else(|| self.headers.program(d.block))
                        .unwrap_or_else(|| "Block".into()),
                    since: d.since,
                })
                .collect();
        }
        session
    }

    /// Sends the shown window's layout and zoom; a window with no blocks
    /// ends the GUI window, unless its blocks are detached (D61).
    fn layout(&self, out: &mut impl FnMut(Out) -> bool) -> bool {
        let (layout, focused) = self.model.view();
        let floats = self.floats();
        let tiled = layout.map(|l| tree(l, &mut self.state.shown().keys));
        self.keep_focus_in(self.model.shown_blocks(), focused);
        self.state.shown().tiled = layout.map(Layout::blocks).unwrap_or_default();
        // A window of floats alone is alive: the first float stands for the
        // tile under them, which draws nothing, as it floats (C42).
        let shown = tiled.or_else(|| floats.first().map(|f| Tree::Pane(f.key)));
        if shown.is_none() && !self.model.detached().is_empty() {
            return out(Out::Empty);
        }
        let ended = shown.is_none();
        // With the layout, so a block that goes from a tile to a float keeps
        // its pane.
        out(Out::Layout(shown, floats)) && !ended && out(Out::Zoom(self.zoomed()))
    }

    /// Keeps the focus Reattach places beside on a block `laid_out`:
    /// the server's `focused` one, else the first (D61). A block just
    /// detached can't be.
    fn keep_focus_in(&self, laid_out: Vec<BlockId>, focused: Option<BlockId>) {
        let shown = &mut *self.state.shown();
        let kept = shown
            .focus
            .and_then(|k| shown.keys.id(k))
            .is_some_and(|b| laid_out.contains(&b));
        if kept {
            return;
        }
        let block = focused
            .filter(|b| laid_out.contains(b))
            .or_else(|| laid_out.first().copied());
        shown.focus = block.map(|b| shown.keys.key(b));
    }

    /// The shown window's floats as the window knows them; none from a
    /// server that does not float.
    fn floats(&self) -> Vec<Pane> {
        match self.state.floats {
            true => floats::panes(&self.model.floats(), &mut self.state.shown().keys),
            false => Vec::new(),
        }
    }

    /// The pane the shown window shows alone, if any.
    fn zoomed(&self) -> Option<u64> {
        let block = self.model.zoomed()?;
        Some(self.state.shown().keys.key(block))
    }

    /// Moves the focus to the shown window's focused block.
    fn focus_shown(&self, out: &mut impl FnMut(Out) -> bool) -> bool {
        let Some(block) = self.model.view().1 else {
            return true;
        };
        let key = self.state.shown().keys.key(block);
        self.state.focus(key);
        out(Out::Focus(key))
    }
}

/// One block's connection, shared by the pane's writer and its reader.
/// A lost connection is handed back by [`Block::revive`], the client the
/// same.
/// What an open explorer tree is told when the lease changes.
type Holding = Box<dyn Fn(bool, u64) + Send>;

/// Carries lease changes to the open explorer. The lease is read under
/// this lock, both when a hook is installed and when a change is
/// delivered, so a change made while the explorer starts is neither
/// missed nor overwritten by the start's older value, and deliveries
/// reach the hook in order, each with the value current at the time.
#[derive(Default)]
struct Follow(Mutex<Option<Holding>>);

impl Follow {
    /// Starts following: `start` gets the lease as `now` reads it and
    /// returns what it built with the hook that gets later changes.
    fn attach<T>(
        &self,
        now: impl FnOnce() -> (bool, u64),
        start: impl FnOnce(bool, u64) -> (T, Holding),
    ) -> T {
        let mut slot = lock(&self.0);
        let (held, lost) = now();
        let (built, hook) = start(held, lost);
        *slot = Some(hook);
        built
    }

    /// Delivers the lease as `now` reads it, if anything follows.
    fn notify(&self, now: impl FnOnce() -> (bool, u64)) {
        let slot = lock(&self.0);
        if let Some(hook) = &*slot {
            let (held, lost) = now();
            hook(held, lost);
        }
    }

    fn detach(&self) {
        *lock(&self.0) = None;
    }
}

struct Block {
    block: BlockId,
    /// The server's socket, to bring this pane's own connection back.
    socket: PathBuf,
    /// [`State::takeovers`].
    takeovers: Arc<Mutex<()>>,
    /// The window's state for this host was retired ([`retire`]): the pane
    /// takes nothing over and revives nothing on the host's server any more.
    retired: Arc<AtomicBool>,
    /// Test only: runs in [`Block::revive`] after its retirement check.
    #[cfg(test)]
    between: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    /// The client the server made of this connection.
    client: ClientId,
    stream: Mutex<UnixStream>,
    conn: Mutex<Conn<UnixStream>>,
    /// How to take the client over, if the server allows it.
    takeover: Mutex<Option<Takeover>>,
    /// Where a revived connection goes to the reader; taken when the
    /// pane is dropped, which ends the reader.
    revive: Mutex<Option<Sender<Conn<UnixStream>>>>,
    next: AtomicU64,
    lease: Mutex<Lease>,
    /// The server takes lease requests on this connection, so the window
    /// is told where taking the block over stands (D153).
    requests: bool,
    /// Where the window hears of it, while the reader runs, and what it
    /// heard last.
    to_window: Mutex<Option<SyncSender<Feed>>>,
    told: Mutex<Option<Take>>,
    /// The server lists folders on this connection (`terminal.list-dir`).
    lists: bool,
    /// The server answers the workspace tree's calls on this connection
    /// (`WORKSPACE`), and, beyond them, the marks and stat (`WORKSPACE_STATUS`).
    workspace: bool,
    status: bool,
    /// The tree may ask which block changed what (`WORKSPACE_ATTRIBUTION`,
    /// unless `RUSTY_MUX_ATTRIBUTION=off`; gui-design D108).
    attributed: bool,
    /// Told whether this client holds the lease, after each change to it,
    /// while an explorer tree is open on the block.
    holding: Follow,
    /// The server asks this connection's client for clipboard reads
    /// (C54), so the window answers them, not the pane's own grid.
    clipboard: bool,
    /// Who waits for a listing, by request number.
    listings: Mutex<HashMap<u64, ListDone>>,
    /// The server sends this connection's screens and output without Kitty
    /// pixels (C53 S2b), so the grid accepts shape declarations and the
    /// pixels are fetched.
    lazy_images: AtomicBool,
    /// Images being fetched, so one is asked for once.
    fetching: Mutex<std::collections::HashSet<u32>>,
    /// The server takes files on this connection (C82).
    uploads: bool,
    /// The server gives files on this connection (C83).
    downloads: bool,
    /// The server re-runs an ended command on this connection (C45, D338).
    reruns: bool,
    /// Who waits for an upload or download chunk's answer, by request number.
    uploading: Mutex<HashMap<u64, Sender<Result<String, String>>>>,
    /// The server tunnels ports on this connection (C81).
    forwards: bool,
    /// The run that tunnels this pane's ports, once one was asked for.
    forwarder: Mutex<Option<Forwarder>>,
    /// Which connection the block is on: 0 at first, and one more at each
    /// [`Block::revive`]. A forward belongs to the connection it started on.
    conn_gen: AtomicU64,
    /// Whether the window wants the lease now: set in memory, under the
    /// `shown` lock with the focus it follows, and applied by
    /// [`Block::apply_wanted`], which reads it as late as it can.
    wanted: AtomicBool,
    /// `wanted` changed since an apply began.
    stale: AtomicBool,
    /// An apply is under way; a later one leaves its want to it.
    applying: AtomicBool,
}

/// What a pane shares with the window's state for its host.
#[derive(Clone, Copy)]
struct Shared<'a> {
    takeovers: &'a Arc<Mutex<()>>,
    retired: &'a Arc<AtomicBool>,
}

/// Numbers the forward runs of every pane, so none is taken for another.
static RUNS: AtomicU64 = AtomicU64::new(1);

/// Request numbers of a pane's forwards start here, apart from
/// [`Block::next`]'s.
const FORWARD_REQ: u64 = 1 << 40;

/// Frames queued for a pane's forward run, and asks queued for it.
const FORWARD_FRAMES: usize = 1024;
const FORWARD_WANTS: usize = 16;

/// The file name a download is saved as: the last part of the server's
/// `path`, whatever separator that host uses. `None` when there is none, or
/// when it could climb out of the Downloads folder.
fn saved_name(path: &str) -> Option<String> {
    let name = path.rsplit(['/', '\\']).next()?;
    let bad = name.is_empty() || name == "." || name == ".." || name.contains([':', '\0']);
    (!bad).then(|| name.to_owned())
}

/// This machine's Downloads folder, if it has one.
fn downloads_dir() -> Option<PathBuf> {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })?;
    let dir = PathBuf::from(home).join("Downloads");
    dir.is_dir().then_some(dir)
}

/// Creates `name` in `dir`, or `name-1`, `name-2`... when it is taken, never
/// replacing a file; the open file and its path.
fn create_unique(dir: &Path, name: &str) -> Result<(std::fs::File, PathBuf), String> {
    for n in 0..1000 {
        let file = match n {
            0 => name.to_owned(),
            n => format!("{name}-{n}"),
        };
        let path = dir.join(file);
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(f) => return Ok((f, path)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(format!("{}: {e}", path.display())),
        }
    }
    Err(format!("too many files named {name} in {}", dir.display()))
}

/// Bytes in one chunk of an upload. Each is written under the lock typing
/// shares, so a small one keeps a slow link from holding up keystrokes for
/// long.
const UPLOAD_CHUNK: usize = 64 << 10;

/// Bounds a write to the server by [`WRITE_WAIT`], so one that stalls ends
/// the connection instead of holding the writer's lock, and typing with it,
/// for ever.
fn bound_writes(stream: &UnixStream) -> Result<(), String> {
    stream
        .set_write_timeout(Some(WRITE_WAIT))
        .map_err(|e| format!("cannot bound writes to the server: {e}"))
}

/// Bounds the control connection's writes by [`CONTROL_WRITE_WAIT`]. They
/// are made on the window's event loop, so a server that stops reading must
/// cost it seconds, not [`WRITE_WAIT`].
fn bound_control(stream: &UnixStream) {
    // Without a bound the connection is let go: a stall must not be silent.
    if stream.set_write_timeout(Some(CONTROL_WRITE_WAIT)).is_err() {
        let _ = stream.shutdown(Shutdown::Both);
    }
}

/// A control connection over `stream`, its writes bounded.
fn control_conn(stream: UnixStream) -> Conn<UnixStream> {
    bound_control(&stream);
    Conn::new(stream)
}

/// Sends `message` on the control connection; one that stalls past the
/// bound lets the connection go (the events reader then reconnects).
fn send_control(control: &mut Conn<UnixStream>, message: &Message) -> std::io::Result<()> {
    let sent = control.send(message);
    drop_on_failure(control.get_ref(), sent)
}

/// `wrote`, a write to the server's connection `stream`; a failed one, a
/// timed-out one too, may have left half a frame on the wire, so the
/// connection is let go and the error is one nobody retries (a timeout
/// would be resent whole behind its own prefix).
fn drop_on_failure<T>(stream: &UnixStream, wrote: std::io::Result<T>) -> std::io::Result<T> {
    use std::io::ErrorKind::{Interrupted, TimedOut, WouldBlock};
    let Err(e) = wrote else { return wrote };
    let _ = stream.shutdown(Shutdown::Both);
    Err(match e.kind() {
        WouldBlock | TimedOut | Interrupted => std::io::ErrorKind::BrokenPipe.into(),
        _ => e,
    })
}

/// The bytes of file data in one chunk's `terminal.upload` arguments.
fn chunk_len(args: &[(String, Value)]) -> u64 {
    args.iter()
        .find_map(|(k, v)| match v {
            Value::Bytes(b) if k == "data" => Some(b.len() as u64),
            _ => None,
        })
        .unwrap_or(0)
}

/// How long a write to the server may take before the connection is let go.
const WRITE_WAIT: Duration = Duration::from_secs(30);

/// How long a write to the control connection may take. It is short: the
/// window's event loop makes these writes.
const CONTROL_WRITE_WAIT: Duration = Duration::from_secs(5);

/// How long the server may take to answer one chunk of an upload.
const UPLOAD_WAIT: Duration = Duration::from_secs(30);

/// How long a port may take to be listened on.
const LISTEN_WAIT: Duration = Duration::from_secs(10);

/// A pane's running [`forward::run_fed`], and what it listens on.
struct Forwarder {
    /// This run's number (see [`RUNS`]).
    id: u64,
    /// The connection it tunnels over (see [`Block::conn_gen`]).
    conn: u64,
    /// What the reader passes it of the server's frames; bounded, so a run
    /// that stalls never makes the reader wait or the queue grow.
    frames: SyncSender<Message>,
    wants: SyncSender<Want>,
    stop: Arc<AtomicBool>,
    /// The local port of each remote port listened on.
    ports: HashMap<u16, u16>,
}

/// Writes frames to a block's connection, whole, under its lock, so they
/// never interleave with the pane's own.
struct ConnWriter(Arc<Block>, Arc<AtomicBool>, u64);

impl std::io::Write for ConnWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        // The check and the write are one step under the connection's lock,
        // as is the swap of the connection (`Block::revive`), so a stopped
        // run never writes through the connection that replaced its own.
        let mut conn = lock(&self.0.conn);
        // Stopped, or the block is on another connection than the run's.
        if self.1.load(Ordering::SeqCst) || self.0.conn_gen.load(Ordering::SeqCst) != self.2 {
            return Err(std::io::ErrorKind::BrokenPipe.into());
        }
        let wrote = conn.write_raw(buf);
        drop_on_failure(&lock(&self.0.stream), wrote)?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Why a block's reader stopped reading a connection.
enum Read {
    /// The connection ended: wait for it to be revived.
    Lost,
    /// The block closed, the window dropped the pane or a checkpoint was
    /// bad: the pane ends.
    Ended,
}

impl Block {
    /// Connects to `block`, attaches and starts its reader.
    fn open(
        socket: &Path,
        link: Shared<'_>,
        block: BlockId,
        place: (u16, u16),
    ) -> Result<(PaneWriter, Inbox<Feed>), String> {
        let by = Instant::now() + HANDSHAKE;
        let opened =
            reach_with(socket, block, None, BLOCK, true, by, &NEVER).map_err(|m| match m {
                Missed::Retry(why) | Missed::Broken(why, _) => why,
                Missed::Dropped => "the server let the client go".into(),
            })?;
        bound_writes(&opened.stream)?;
        let (revive, revived) = std::sync::mpsc::channel();
        let shared = Arc::new(Block {
            block,
            socket: socket.to_path_buf(),
            takeovers: Arc::clone(link.takeovers),
            retired: Arc::clone(link.retired),
            #[cfg(test)]
            between: Mutex::new(None),
            client: opened.client,
            stream: Mutex::new(opened.stream),
            conn: Mutex::new(opened.writer),
            takeover: Mutex::new(opened.takeover),
            revive: Mutex::new(Some(revive)),
            next: AtomicU64::new(1),
            lease: Mutex::new(Lease::at(place)),
            requests: opened.features.contains(Features::LEASE_REQUESTS),
            to_window: Mutex::new(None),
            told: Mutex::new(None),
            lists: opened
                .features
                .contains(Features::BLOCK_CALL.union(Features::DIR_LISTING)),
            workspace: opened
                .features
                .contains(Features::BLOCK_CALL.union(Features::WORKSPACE)),
            status: opened.features.contains(Features::WORKSPACE_STATUS),
            attributed: opened.features.contains(Features::WORKSPACE_ATTRIBUTION)
                && rusty_mux_client::workspace::attribution_from(
                    std::env::var_os("RUSTY_MUX_ATTRIBUTION").as_deref(),
                ),
            holding: Follow::default(),
            listings: Mutex::new(HashMap::new()),
            lazy_images: AtomicBool::new(opened.lazy_images),
            fetching: Mutex::new(Default::default()),
            clipboard: opened.features.contains(Features::CLIPBOARD),
            uploads: opened
                .features
                .contains(Features::BLOCK_CALL.union(Features::UPLOAD)),
            downloads: opened
                .features
                .contains(Features::BLOCK_CALL.union(Features::DOWNLOAD)),
            reruns: opened
                .features
                .contains(Features::BLOCK_CALL.union(Features::HOLD)),
            uploading: Mutex::new(HashMap::new()),
            forwards: opened.features.contains(Features::PORT_FORWARD),
            forwarder: Mutex::new(None),
            conn_gen: AtomicU64::new(0),
            wanted: AtomicBool::new(false),
            stale: AtomicBool::new(false),
            applying: AtomicBool::new(false),
        });
        shared.send(|req| Message::Attach { req, block });
        let (tx, feed) = std::sync::mpsc::sync_channel(FEED_AHEAD);
        *lock(&shared.to_window) = Some(tx.clone());
        shared.tell(Take::Rest);
        let reader = Arc::clone(&shared);
        let conn = opened.conn;
        std::thread::Builder::new()
            .name(format!("mux-block-{block}"))
            .spawn(move || reader.read(conn, &revived, &tx))
            .map_err(|e| e.to_string())?;
        Ok((PaneWriter(shared), feed))
    }

    fn lease(&self) -> MutexGuard<'_, Lease> {
        self.lease.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// How to take the block's client over now.
    fn takeover(&self) -> Option<Takeover> {
        *lock(&self.takeover)
    }

    /// Hands the block the connection `opened` took its client over on
    /// (handoff D110): the reader moves to it, where the server sends the
    /// screen again (an attached client's takeover), and the lease is
    /// asked for again if wanted, as silence may have lost it.
    fn revive(&self, opened: Opened) {
        if self.retired.load(Ordering::Acquire) {
            // Late: its window moved to another host. Not installed.
            let _ = opened.stream.shutdown(Shutdown::Both);
            return;
        }
        #[cfg(test)]
        if let Some(between) = lock(&self.between).take() {
            between();
        }
        if bound_writes(&opened.stream).is_err() {
            // Unbounded writes could hang the pane: let the connection go
            // and the pane reconnects.
            let _ = opened.stream.shutdown(Shutdown::Both);
            return;
        }
        *lock(&self.takeover) = opened.takeover;
        {
            // The runs of the old connection end before the new one is
            // written to, under the writer's lock: no gap between them.
            let mut conn = lock(&self.conn);
            // Counted before the runs end: one started from here on is of
            // the new connection, which it writes to once this lock is let go.
            self.conn_gen.fetch_add(1, Ordering::SeqCst);
            self.stop_forwards();
            *conn = opened.writer;
        }
        let old = std::mem::replace(&mut *lock(&self.stream), opened.stream);
        // The reader leaves the old connection once it ends.
        let _ = old.shutdown(Shutdown::Both);
        if let Some(revive) = &*lock(&self.revive) {
            let _ = revive.send(opened.conn);
        }
        // Retired since the check above: the connection just installed is
        // let go unused, and the lease is not asked for on it (`update`).
        if self.retired.load(Ordering::SeqCst) {
            let _ = lock(&self.stream).shutdown(Shutdown::Both);
        }
        self.update(|lease, send| lease.revived(send));
    }

    fn send(&self, make: impl FnOnce(u64) -> Message) -> u64 {
        self.write(false, make)
    }

    /// [`Block::send`] for what asks the server for more (lease asks, a
    /// resize): not written once the host is retired, the check made where
    /// the write is admitted, after any wait for the writer's two locks. A
    /// request admitted before the flag flipped is in flight, and stays so.
    fn send_asking(&self, make: impl FnOnce(u64) -> Message) -> u64 {
        self.write(true, make)
    }

    fn write(&self, asking: bool, make: impl FnOnce(u64) -> Message) -> u64 {
        let req = self.next.fetch_add(1, Ordering::Relaxed);
        let conn = &mut self.conn.lock().unwrap_or_else(PoisonError::into_inner);
        let stream = lock(&self.stream);
        // Admission, with both writer locks held: the linearization point.
        // Past it the request is in flight, written or not yet.
        if asking && self.retired.load(Ordering::SeqCst) {
            return req;
        }
        // A failed send ends the reader too, which ends the pane.
        let _ = drop_on_failure(&stream, conn.send(&make(req)));
        req
    }

    /// Asks the server to list `path` (the block's folder when `None`) and
    /// calls `done` with the answer, or with why there is none.
    fn list_dir(&self, path: Option<String>, done: ListDone) {
        let args = path
            .map(|p| ("path".into(), Value::Text(p)))
            .into_iter()
            .collect();
        self.call("terminal.list-dir", args, done);
    }

    /// Calls `method` on the block and gives `done` the answer text, or
    /// why there is none.
    fn call(&self, method: &str, args: Vec<(String, Value)>, done: ListDone) {
        let block = self.block;
        let mut done = Some(done);
        self.send(|req| {
            if let Some(done) = done.take() {
                lock(&self.listings).insert(req, done);
            }
            Message::BlockCall {
                req,
                block,
                method: method.into(),
                args,
            }
        });
    }

    /// Sends the file at `path` in chunks, from a thread of its own, and
    /// calls `done` with its path on the server. Needs the lease, as the
    /// server does. A chunk the server leaves unanswered for [`UPLOAD_WAIT`],
    /// or a lost connection, ends it; see `rusty_mux_client::upload::send`
    /// for what an error after the last chunk means.
    fn upload(
        self: &Arc<Self>,
        path: std::path::PathBuf,
        progress: UploadProgress,
        done: UploadDone,
    ) {
        if !self.lease().held {
            return done(Err(
                "Another client holds this block's input; take it over to send files.".into(),
            ));
        }
        let Some(name) = path.file_name().map(|n| n.to_string_lossy().into_owned()) else {
            return done(Err("that is not a file".into()));
        };
        let block = Arc::clone(self);
        std::thread::spawn(move || done(block.upload_file(&path, &name, &progress)));
    }

    fn upload_file(
        &self,
        path: &std::path::Path,
        name: &str,
        progress: &UploadProgress,
    ) -> Result<String, String> {
        // Looked at before it is opened: opening a FIFO would wait for a
        // writer for ever and the upload would never answer.
        let not_file = || format!("{} is not a file", path.display());
        let looked = std::fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
        if !looked.is_file() {
            return Err(not_file());
        }
        let mut file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
        if !file.metadata().is_ok_and(|m| m.is_file()) {
            return Err(not_file());
        }
        let id = self.block;
        let total = looked.len();
        let mut sent = 0u64;
        let mut shown = None;
        rusty_mux_client::upload::send_with(name, &mut file, UPLOAD_CHUNK, |args| {
            let len = chunk_len(&args);
            let (tx, rx) = channel();
            let mut args = Some(args);
            let req = self.send(|req| {
                lock(&self.uploading).insert(req, tx);
                Message::BlockCall {
                    req,
                    block: id,
                    method: "terminal.upload".into(),
                    args: args.take().unwrap_or_default(),
                }
            });
            // Answered by the reader; a lost connection drops the sender.
            let answer = rx.recv_timeout(UPLOAD_WAIT);
            lock(&self.uploading).remove(&req);
            let text = answer
                .map_err(|_| std::io::Error::other("the server did not answer"))?
                .map_err(std::io::Error::other)?;
            sent += len;
            // Told when the percent moves, not once per chunk.
            let percent = (sent.min(total) * 100).checked_div(total).unwrap_or(100);
            if shown != Some(percent) {
                shown = Some(percent);
                progress(sent, total);
            }
            Ok(text)
        })
        .map_err(|e| e.to_string())
    }

    /// Fetches the file at `path` in chunks, from a thread of its own, into
    /// the Downloads folder and calls `done` with where it was saved. A chunk
    /// left unanswered for [`UPLOAD_WAIT`], or a lost connection, ends it and
    /// leaves no partial file.
    fn download(self: &Arc<Self>, path: String, progress: DownloadProgress, done: DownloadDone) {
        let Some(name) = saved_name(&path) else {
            return done(Err(format!("{path} is not a file")));
        };
        let block = Arc::clone(self);
        std::thread::spawn(move || done(block.download_file(&path, &name, &progress)));
    }

    fn download_file(
        &self,
        path: &str,
        name: &str,
        progress: &DownloadProgress,
    ) -> Result<String, String> {
        let dir = downloads_dir().ok_or("there is no Downloads folder")?;
        let (mut file, saved) = create_unique(&dir, name)?;
        let id = self.block;
        let mut shown = None;
        let told = |got: u64, total: u64| {
            // Told when the percent moves, not once per chunk.
            let percent = (got.min(total) * 100).checked_div(total).unwrap_or(100);
            if shown != Some(percent) {
                shown = Some(percent);
                progress(got, total);
            }
        };
        let fetched = rusty_mux_client::download::fetch_progress(path, &mut file, told, |args| {
            let (tx, rx) = channel();
            let mut args = Some(args);
            let req = self.send(|req| {
                lock(&self.uploading).insert(req, tx);
                Message::BlockCall {
                    req,
                    block: id,
                    method: "terminal.download".into(),
                    args: args.take().unwrap_or_default(),
                }
            });
            let answer = rx.recv_timeout(UPLOAD_WAIT);
            lock(&self.uploading).remove(&req);
            answer
                .map_err(|_| std::io::Error::other("the server did not answer"))?
                .map_err(std::io::Error::other)
        });
        // Writeback errors (a full quota, say) surface at the sync, not the
        // write: the file counts as saved only once the sync succeeds.
        let fetched = fetched.and_then(|size| file.sync_all().map(|()| size));
        drop(file);
        match fetched {
            Ok(_) => Ok(saved.display().to_string()),
            Err(e) => {
                // Not the file asked for: leave none behind.
                let _ = std::fs::remove_file(&saved);
                Err(e.to_string())
            }
        }
    }

    /// Fetches the pixels of each of `ids` not already being fetched, from
    /// a thread each, and tells the window: [`Feed::Image`], or
    /// [`Feed::ImageGone`] when the server cannot give it (C53 S2b).
    fn fetch_images(self: &Arc<Self>, ids: &[u32]) {
        for &id in ids {
            if !lock(&self.fetching).insert(id) {
                continue;
            }
            let block = Arc::clone(self);
            std::thread::spawn(move || {
                let step = match block.read_image(id) {
                    Ok((w, h, pixels)) => Feed::Image { id, w, h, pixels },
                    Err(why) => {
                        eprintln!("wheelhouse: image {id}: {why}");
                        Feed::ImageGone(id)
                    }
                };
                if let Some(tell) = &*lock(&block.to_window) {
                    let _ = tell.send(step);
                }
                lock(&block.fetching).remove(&id);
            });
        }
    }

    /// Reads image `id` whole with `terminal.blob-read`: its size line and
    /// base64 pages, until the size is in. The image must not change
    /// between pages; a changed size fails the read.
    fn read_image(&self, id: u32) -> Result<(usize, usize, Vec<Option<u32>>), String> {
        let mut bytes: Vec<u8> = Vec::new();
        let mut total = None;
        loop {
            let args = vec![
                ("image".to_owned(), Value::Lines(id)),
                ("offset".to_owned(), Value::Lines(bytes.len() as u32)),
            ];
            let text = self.blob_call(args)?;
            let (size, body) = text.split_once('\n').ok_or("a reply without a size")?;
            let size: usize = size.parse().map_err(|_| "a bad size")?;
            if size > IMAGE_BYTES_MAX || total.is_some_and(|t| t != size) {
                return Err("the image changed or is too large".into());
            }
            total = Some(size);
            let page = rusty_mux_client::attach::decode_base64(body).map_err(|_| "bad base64")?;
            if page.is_empty() {
                return Err("the image ended early".into());
            }
            bytes.extend(page);
            if bytes.len() >= size {
                break;
            }
        }
        decode_image(&bytes)
    }

    /// Calls `terminal.blob-read` and waits for its answer text.
    fn blob_call(&self, args: Vec<(String, Value)>) -> Result<String, String> {
        let (tx, rx) = channel();
        let mut args = Some(args);
        let block = self.block;
        let req = self.send(|req| {
            lock(&self.uploading).insert(req, tx);
            Message::BlockCall {
                req,
                block,
                method: "terminal.blob-read".into(),
                args: args.take().unwrap_or_default(),
            }
        });
        let answer = rx.recv_timeout(UPLOAD_WAIT);
        lock(&self.uploading).remove(&req);
        answer.map_err(|_| "the server did not answer".to_owned())?
    }

    /// Answers every waiting listing with `why`: its connection is gone.
    fn fail_listings(&self, why: &str) {
        // Dropped senders end the uploads waiting on them.
        lock(&self.uploading).clear();
        let waiting: Vec<_> = lock(&self.listings).drain().collect();
        for (_, done) in waiting {
            done(Err(why.into()));
        }
    }

    /// Hands an upload chunk's answer to whoever waits for `req`; whether
    /// someone did.
    fn uploaded(&self, req: u64, answer: Result<String, String>) -> bool {
        let tx = lock(&self.uploading).remove(&req);
        tx.map(|tx| tx.send(answer)).is_some()
    }

    /// Hands a listing's answer to whoever waits for `req`; whether
    /// someone did.
    fn listed(&self, req: u64, answer: Listed) -> bool {
        let done = lock(&self.listings).remove(&req);
        done.map(|done| done(answer)).is_some()
    }

    /// Listens on this machine for `port` of the block's host (C81) and
    /// calls `done` with the local port. Needs the lease, as the server
    /// does; a port already listened on answers with its listener. What
    /// the server later refuses closes the connection that asked.
    fn forward(self: &Arc<Self>, port: u16, done: ForwardDone) {
        if !self.lease().held {
            return done(Err(
                "Another client holds this block's input; take it over to forward.".into(),
            ));
        }
        let (answer, answered) = channel();
        let generation = {
            let mut forwarder = lock(&self.forwarder);
            if let Some((run, local)) = forwarder
                .as_ref()
                .and_then(|f| Some((f.id, *f.ports.get(&port)?)))
            {
                return done(Ok(Bound { local, run }));
            }
            let run = forwarder.get_or_insert_with(|| self.start_forwarder());
            let generation = Arc::clone(&run.stop);
            let want = Want {
                spec: Spec {
                    local: None,
                    remote: port,
                },
                answer,
            };
            match run.wants.try_send(want) {
                Ok(()) => {}
                Err(TrySendError::Full(_)) => {
                    return done(Err("too many forwards are waiting; try again".into()));
                }
                Err(TrySendError::Disconnected(_)) => {
                    *forwarder = None;
                    return done(Err("the forward ended; try again".into()));
                }
            }
            generation
        };
        let block = Arc::clone(self);
        std::thread::spawn(move || {
            let local = match answered.recv_timeout(LISTEN_WAIT) {
                Ok(Ok(bound)) => bound.local,
                Ok(Err(e)) => return done(Err(format!("could not listen here: {e}"))),
                Err(_) => return done(Err("listening here took too long".into())),
            };
            // The run that listened may be gone, and another its replacement:
            // only its own forward counts.
            // Answered under the lock, so a replacement cannot slip between
            // the check and the answer.
            match lock(&block.forwarder).as_mut() {
                Some(run) if Arc::ptr_eq(&run.stop, &generation) => {
                    run.ports.insert(port, local);
                    done(Ok(Bound { local, run: run.id }));
                }
                _ => done(Err("the forward ended; try again".into())),
            }
        });
    }

    /// Starts the run that tunnels this block's ports, over its own
    /// connection: the reader passes it the frames it is for.
    fn start_forwarder(self: &Arc<Self>) -> Forwarder {
        let (frames_tx, frames) = sync_channel(FORWARD_FRAMES);
        let (wants_tx, wants) = sync_channel(FORWARD_WANTS);
        let stop = Arc::new(AtomicBool::new(false));
        let (block, flag) = (Arc::clone(self), Arc::clone(&stop));
        let told = Arc::clone(self);
        let id = RUNS.fetch_add(1, Ordering::Relaxed);
        let conn = self.conn_gen.load(Ordering::SeqCst);
        let spawned = std::thread::Builder::new()
            .name(format!("mux-forward-{}", self.block))
            .spawn(move || {
                let ended = forward::run_fed(
                    block.block,
                    // Apart from every other run's, which may still be closing
                    // its tunnels on this connection.
                    FORWARD_REQ + (id << 24),
                    frames,
                    &wants,
                    ConnWriter(Arc::clone(&block), Arc::clone(&flag), conn),
                    &|| flag.load(Ordering::SeqCst),
                    Box::new(move |refused| told.refused(refused)),
                );
                if let forward::Ended::Lost(e) = ended {
                    eprintln!("wheelhouse: block {}: forwards ended: {e}", block.block);
                }
                // Not a newer run of the same block.
                let mut current = lock(&block.forwarder);
                if current
                    .as_ref()
                    .is_some_and(|f| Arc::ptr_eq(&f.stop, &flag))
                {
                    *current = None;
                }
            });
        if let Err(e) = spawned {
            eprintln!("wheelhouse: block {}: starting forwards: {e}", self.block);
        }
        Forwarder {
            id,
            conn,
            frames: frames_tx,
            wants: wants_tx,
            stop,
            ports: HashMap::new(),
        }
    }

    /// Tells the window a forward ended with a reason, such as a dial
    /// nothing answered.
    fn refused(&self, refused: forward::Refused) {
        if let Some(tell) = &*lock(&self.to_window) {
            // A full feed drops the notice rather than stall the forwards.
            let _ = tell.try_send(Feed::ForwardRefused {
                port: refused.remote,
                reason: refused.reason,
            });
        }
    }

    /// Ends the block's forwards, if any: its connection is going away.
    fn stop_forwards(&self) {
        if let Some(run) = lock(&self.forwarder).take() {
            run.stop.store(true, Ordering::SeqCst);
        }
    }

    /// Ends the forwards of connection `conn`, which the reader of that
    /// connection lost; the run of a newer connection is not its to end.
    fn stop_forwards_of(&self, conn: u64) {
        let mut forwarder = lock(&self.forwarder);
        if let Some(run) = forwarder.take_if(|f| f.conn == conn) {
            run.stop.store(true, Ordering::SeqCst);
        }
    }

    /// Hands the forward run of connection `conn` a frame that connection
    /// brought, if it is the run's.
    fn to_forwards(&self, conn: u64, message: Message) {
        let mut forwarder = lock(&self.forwarder);
        let Some(run) = forwarder.as_ref().filter(|f| f.conn == conn) else {
            return;
        };
        // The reader never waits: a run that cannot keep up is ended, and
        // the next click starts a fresh one.
        if let Err(TrySendError::Full(_)) = run.frames.try_send(message) {
            eprintln!("wheelhouse: block {}: forwards fell behind", self.block);
            // Dropped, not stopped: its frames end, so the run closes its
            // tunnels on the server while its writer still works.
            forwarder.take();
        }
    }

    /// Asks for the lease when `wanted`, or gives it back when not.
    #[cfg(all(test, target_os = "linux"))]
    fn want_lease(&self, wanted: bool) {
        self.want(wanted);
        self.apply_wanted();
    }

    /// Records whether the lease is wanted. In memory only: the caller holds
    /// the `shown` lock, so the latest focus is the last recorded.
    fn want(&self, wanted: bool) {
        self.wanted.store(wanted, Ordering::SeqCst);
        self.stale.store(true, Ordering::SeqCst);
    }

    /// Brings the lease to what is wanted now. One apply runs at a time: a
    /// caller that finds another under way leaves it the latest want, which
    /// it reads again before it ends, so no caller waits on another's
    /// stalled write.
    fn apply_wanted(&self) {
        if self.applying.swap(true, Ordering::AcqRel) {
            return;
        }
        self.apply_owned();
    }

    /// [`Self::apply_wanted`] for the one that already owns the apply: it
    /// set `applying` before anyone else could see the block.
    fn apply_owned(&self) {
        loop {
            self.stale.store(false, Ordering::SeqCst);
            self.update(|lease, send| lease.want(self.wanted.load(Ordering::SeqCst), send));
            if self.stale.load(Ordering::SeqCst) {
                continue;
            }
            self.applying.store(false, Ordering::SeqCst);
            // A want recorded between the check and the release.
            if !self.stale.load(Ordering::SeqCst) || self.applying.swap(true, Ordering::AcqRel) {
                return;
            }
        }
    }

    /// Runs `f` on the lease with a way to send its requests, then fits
    /// the block to its place and tells the window where taking it over
    /// stands.
    fn update(&self, f: impl FnOnce(&mut Lease, &mut dyn FnMut(LeaseAsk) -> u64)) {
        let block = self.block;
        let mut lease = self.lease();
        let mut send = |ask: LeaseAsk| {
            // Retirement fences asking the host's server for more (see
            // `send_asking`); giving the lease back is still told, as a
            // detach is.
            let make = |req| match ask {
                LeaseAsk::Acquire => Message::AcquireLease { req, block },
                LeaseAsk::Release => Message::ReleaseLease { req, block },
                LeaseAsk::Request => Message::RequestLease { req, block },
            };
            match ask {
                LeaseAsk::Release => self.send(make),
                _ => self.send_asking(make),
            }
        };
        f(&mut lease, &mut send);
        self.fit(&mut lease);
        let take = lease.take();
        // Not under the lease: the feed may block while it is full.
        drop(lease);
        self.tell(take);
        self.holding.notify(|| {
            let lease = self.lease();
            (lease.held, lease.lost)
        });
    }

    /// Tells the window `take`, when it changed and the server takes
    /// lease requests (gui-design D64).
    fn tell(&self, take: Take) {
        if !self.requests {
            return;
        }
        let mut told = lock(&self.told);
        if *told == Some(take) {
            return;
        }
        *told = Some(take);
        if let Some(tell) = &*lock(&self.to_window) {
            // A window gone ends the reader too.
            let _ = tell.send(Feed::Take(take));
        }
    }

    /// Resizes the block to its place when the lease allows and it is not
    /// that size already asked for.
    fn fit(&self, lease: &mut Lease) {
        let Some((cols, rows)) = lease
            .place
            .filter(|p| lease.held && lease.sizing != Some(*p))
        else {
            return;
        };
        let Ok(size) = Size::new(cols, rows) else {
            return;
        };
        lease.sizing = Some((cols, rows));
        let block = self.block;
        self.send_asking(|req| Message::Resize { req, block, size });
    }

    /// Reads the block's connections into feed steps, each revived one
    /// after the last ends, until the block closes or the window drops
    /// the pane.
    fn read(
        &self,
        mut conn: Conn<UnixStream>,
        revived: &Inbox<Conn<UnixStream>>,
        feed: &SyncSender<Feed>,
    ) {
        // The connection this reader is on, counted as `conn_gen` is.
        let mut on = 0;
        while let Read::Lost = self.read_one(&mut conn, feed, on) {
            self.fail_listings("the connection to the server was lost");
            // Its tunnels are gone with the connection, and only its own.
            self.stop_forwards_of(on);
            // The lease went with it: input is refused, not written to a
            // dead socket, and the window is told.
            self.lost(on);
            let Some(next) = self.recover(revived) else {
                break;
            };
            conn = next;
            on += 1;
            self.offline(false);
        }
        // The feed ends with the reader, which ends the pane.
        *lock(&self.to_window) = None;
        self.fail_listings("the block ended");
        self.stop_forwards();
    }

    /// Connection `on` ended: its lease is gone, input is refused and the
    /// window is told. Not if a revival already installed a newer
    /// connection: its lease is asking, and this loss is not news.
    fn lost(&self, on: u64) {
        let mut applied = false;
        self.update(|lease, _| {
            if self.conn_gen.load(Ordering::SeqCst) == on {
                lease.disconnected();
                applied = true;
            }
        });
        // Not under the lease: the feed may block while it is full.
        if applied {
            self.offline(true);
        }
    }

    /// Tells the window the pane's own connection is down or back: its
    /// header says so, while input is refused (gui-design D1299).
    fn offline(&self, down: bool) {
        if let Some(tell) = &*lock(&self.to_window) {
            // A window gone ends the reader too.
            let _ = tell.send(Feed::Offline(down));
        }
    }

    /// The next connection of a block whose own ended: the one the control
    /// connection's recovery revives it on, or else one this pane takes its
    /// client over on itself, retried with [`backoff`]. `None` when the pane
    /// ended or the server no longer knows the client.
    fn recover(&self, revived: &Inbox<Conn<UnixStream>>) -> Option<Conn<UnixStream>> {
        // A retired host's pane ends with it, a revival already queued for
        // it too: it never becomes active.
        let live = |next| (!self.retired.load(Ordering::Acquire)).then_some(next);
        if self.takeover().is_none() {
            return revived.recv().ok().and_then(live);
        }
        let mut tries = 0;
        loop {
            match revived.recv_timeout(backoff(tries)) {
                Ok(next) => return live(next),
                Err(RecvTimeoutError::Disconnected) => return None,
                Err(RecvTimeoutError::Timeout) => {}
            }
            let _one = lock(&self.takeovers);
            // No takeover of a retired host's server, whatever waited for
            // the lock meanwhile.
            if self.retired.load(Ordering::Acquire) {
                return None;
            }
            // The control connection's recovery may have come first.
            if let Ok(next) = revived.try_recv() {
                return live(next);
            }
            let token = self.takeover()?;
            let by = Instant::now() + HANDSHAKE;
            // Retiring the host cancels a handshake in flight; one already
            // answered has spent the token on the server, which is not
            // undone: its connection is closed unused.
            let reached = reach_with(
                &self.socket,
                self.block,
                Some(token),
                BLOCK,
                false,
                by,
                &self.retired,
            );
            match reached {
                // Read back from the channel, as a revival by the control
                // connection is.
                Ok(opened) if self.retired.load(Ordering::Acquire) => {
                    let _ = opened.stream.shutdown(Shutdown::Both);
                    return None;
                }
                Ok(opened) => self.revive(opened),
                // The server no longer knows the client.
                Err(Missed::Dropped) => return None,
                Err(_) => tries += 1,
            }
        }
    }

    /// Reads one connection into feed steps; the screen comes first, as
    /// a checkpoint.
    fn read_one(&self, conn: &mut Conn<UnixStream>, feed: &SyncSender<Feed>, on: u64) -> Read {
        let block = self.block;
        let mut checkpoint = Some(Receiver::default());
        // `None` once the history stream failed: the rest is ignored.
        let mut history = Some(HistoryReceiver::default());
        while let Ok(message) = conn.recv() {
            let step = match message {
                Message::Checkpoint {
                    block: b,
                    offset,
                    total,
                    data,
                } if b == block => {
                    let pushed = checkpoint.as_mut().map(|c| c.push(offset, total, &data));
                    if !matches!(pushed, Some(Ok(()))) {
                        eprintln!("wheelhouse: block {block}: a bad checkpoint");
                        return Read::Ended;
                    }
                    continue;
                }
                Message::Ready { block: b } if b == block => {
                    match checkpoint.take().map(Receiver::finish) {
                        Some(Ok((mut grid, parser))) => {
                            grid.set_accepts_stubs(self.lazy_images.load(Ordering::SeqCst));
                            Feed::Screen(Box::new(grid), Box::new(parser))
                        }
                        _ => {
                            eprintln!("wheelhouse: block {block}: a bad checkpoint");
                            return Read::Ended;
                        }
                    }
                }
                Message::History {
                    block: b,
                    offset,
                    total,
                    data,
                } if b == block && checkpoint.is_none() => {
                    let Some(receiver) = history.as_mut() else {
                        continue;
                    };
                    match receiver.push(offset, total, &data) {
                        Ok(Some(batch)) => Feed::History(batch),
                        Ok(None) => continue,
                        Err(err) => {
                            // The screen stands; only older history is lost.
                            eprintln!("wheelhouse: block {block}: bad history: {err}");
                            history = None;
                            continue;
                        }
                    }
                }
                Message::Output { block: b, data } if b == block => Feed::Bytes(data),
                Message::ClipboardRead {
                    block: b,
                    selection,
                } if b == block => Feed::ClipboardRead {
                    primary: selection == Selection::Primary,
                },
                Message::Event {
                    event: Event::BlockResized { block: b, size },
                    ..
                } if b == block => {
                    self.lease().sizing = None;
                    Feed::Resized {
                        cols: size.cols(),
                        rows: size.rows(),
                    }
                }
                Message::Event {
                    event: Event::BlockClosed { block: b },
                    ..
                } if b == block => return Read::Ended,
                Message::Event {
                    event: Event::LeaseChanged { block: b, holder },
                    ..
                } if b == block => {
                    // Asked for again once free while wanted (D115); never
                    // taken from a holder.
                    if holder != Some(self.client) {
                        self.update(|lease, send| lease.moved(holder.is_none(), send));
                    }
                    continue;
                }
                Message::Event {
                    event:
                        Event::GrantChanged {
                            block: b,
                            client,
                            until,
                        },
                    ..
                } if b == block && client == self.client => {
                    self.update(|lease, send| lease.granted(until.is_some(), send));
                    continue;
                }
                forward @ (Message::ForwardData { .. }
                | Message::ForwardAck { .. }
                | Message::CloseForward { .. }) => {
                    self.to_forwards(on, forward);
                    continue;
                }
                answer @ (Message::Done { req, .. } | Message::Failed { req, .. })
                    if req >= FORWARD_REQ =>
                {
                    self.to_forwards(on, answer);
                    continue;
                }
                Message::Text { req, text } => {
                    if !self.uploaded(req, Ok(text.clone())) {
                        self.listed(req, Ok(text));
                    }
                    continue;
                }
                Message::Failed { req, reason, .. }
                    if self.uploaded(req, Err(reason.clone()))
                        || self.listed(req, Err(reason.clone())) =>
                {
                    continue;
                }
                Message::Done { req, .. } if self.listed(req, Ok(String::new())) => continue,
                Message::Done { req, .. } => {
                    self.update(|lease, send| lease.answered(req, None, send));
                    continue;
                }
                Message::Failed { req, reason, .. } => {
                    self.update(|lease, send| lease.answered(req, Some(&reason), send));
                    continue;
                }
                _ => continue,
            };
            if feed.send(step).is_err() {
                return Read::Ended;
            }
        }
        Read::Lost
    }
}

/// The window's end of a block: typing and sizing go to the server while
/// the lease is held. Dropping it detaches the block's connection.
struct PaneWriter(Arc<Block>);

/// The explorer tree's way to its block and to the window.
struct BlockPort {
    block: Arc<Block>,
    remote: Remote,
    key: u64,
}

impl WorkspacePort for BlockPort {
    fn call(&self, method: &str, args: Vec<(String, Value)>, done: ListDone) -> bool {
        if !self.block.lease().held {
            return false;
        }
        self.block.call(method, args, done);
        true
    }

    fn show(&self, snapshot: rusty_term::gui::explorer::Snapshot) {
        self.remote.explorer(self.key, snapshot);
    }

    fn now(&self) -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs())
    }
}

/// The most bytes of one image a fetch takes: the store's pixel cap at four
/// bytes each, and the header.
const IMAGE_BYTES_MAX: usize = 16 * 1024 * 1024 * 4 + 8;

/// An image as `terminal.blob-read` serializes it: width and height as
/// little-endian `u32`, then RGBA8 rows, an empty pixel all zero.
fn decode_image(bytes: &[u8]) -> Result<(usize, usize, Vec<Option<u32>>), String> {
    let head = bytes.get(..8).ok_or("no header")?;
    let word = |at: usize| u32::from_le_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]);
    let (w, h) = (word(0) as usize, word(4) as usize);
    let pixels = w
        .checked_mul(h)
        .filter(|&n| n > 0 && n <= IMAGE_BYTES_MAX / 4);
    let n = pixels.ok_or("a bad size")?;
    let rgba = bytes.get(8..8 + n * 4).ok_or("the image is short")?;
    let pixels = rgba
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| {
            (p[3] != 0).then(|| u32::from(p[0]) << 16 | u32::from(p[1]) << 8 | u32::from(p[2]))
        })
        .collect();
    Ok((w, h, pixels))
}

impl BackendHandle for PaneWriter {
    /// Fetches what the pane knows by shape only (C53 S2b).
    fn want_images(&mut self, ids: &[u32]) {
        self.0.fetch_images(ids);
    }

    fn read_into(&mut self, _buf: &mut [u8]) -> std::io::Result<usize> {
        Ok(0) // the block's output comes through the feed
    }

    /// Sends `data` to the block if it holds the lease; else drops it, as
    /// the server would refuse it.
    fn write(&mut self, data: &[u8]) -> std::io::Result<()> {
        if self.0.lease().held {
            let block = self.0.block;
            let data = data.to_vec();
            self.0.send(|req| Message::Input { req, block, data });
        }
        Ok(())
    }

    /// Answers the block's lease holder's read (C54); the server refuses it
    /// from anyone else.
    fn clipboard_reply(&mut self, primary: bool, text: Option<String>) {
        let block = self.0.block;
        let selection = if primary {
            Selection::Primary
        } else {
            Selection::Clipboard
        };
        // Over the limit the server refuses the answer and the program would
        // wait; deny it instead.
        let data = text.map(String::into_bytes).filter(|d| {
            let fits = d.len() <= MAX_CLIPBOARD;
            if !fits {
                eprintln!(
                    "wheelhouse: clipboard answer of {} bytes denied (over the limit)",
                    d.len()
                );
            }
            fits
        });
        self.0.send(|req| Message::ClipboardReply {
            req,
            block,
            selection,
            data,
        });
    }

    fn try_clone(&self) -> std::io::Result<Box<dyn BackendHandle>> {
        Err(std::io::Error::other("a block has one writer"))
    }

    /// Records the block's place, and asks for it when the lease allows.
    fn set_winsize(&mut self, cols: u16, rows: u16) -> std::io::Result<()> {
        let mut lease = self.0.lease();
        lease.place = Some((cols, rows));
        self.0.fit(&mut lease);
        Ok(())
    }

    #[cfg(unix)]
    fn pty_fd(&self) -> std::os::unix::io::RawFd {
        -1
    }
}

impl Drop for PaneWriter {
    /// Detached first: a server keeps a client whose connection just
    /// ends, lease and all, for a reconnect.
    fn drop(&mut self) {
        // No revive: the reader ends with the connection.
        lock(&self.0.revive).take();
        self.0.send(|req| Message::Detach { req });
        let _ = lock(&self.0.stream).shutdown(Shutdown::Both);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The server checks listing against ARCHIVE and replay against
    /// ARCHIVE_REPLAY, each on its own, so the GUI asks for both.
    #[test]
    fn the_gui_asks_for_both_archive_bits() {
        assert!(GUI.contains(Features::ARCHIVE.union(Features::ARCHIVE_REPLAY)));
    }

    fn image(w: u32, h: u32, rgba: &[u8]) -> Vec<u8> {
        [w.to_le_bytes().as_slice(), &h.to_le_bytes(), rgba].concat()
    }

    #[test]
    fn a_blob_decodes_with_transparent_pixels_as_none() {
        let bytes = image(2, 1, &[1, 2, 3, 255, 0, 0, 0, 0]);
        assert_eq!(decode_image(&bytes), Ok((2, 1, vec![Some(0x010203), None])));
    }

    #[test]
    fn a_short_or_empty_blob_is_refused() {
        assert!(decode_image(&image(2, 1, &[0; 4])).is_err());
        assert!(decode_image(&image(0, 1, &[])).is_err());
        assert!(decode_image(&[1, 2]).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_host_is_the_resolved_destination_and_none_where_it_cannot_be_pinned() {
        use super::host_id;
        use std::os::unix::ffi::OsStrExt;
        let dir = std::env::temp_dir().join(format!("wheelhouse-host-{}", std::process::id()));
        drop(std::fs::remove_dir_all(&dir));
        std::fs::create_dir_all(&dir).expect("dir");
        let dir = dir.canonicalize().expect("canonical dir");
        let (real, alias) = (dir.join("real.sock"), dir.join("alias.sock"));
        std::fs::write(&real, b"").expect("file");
        std::os::unix::fs::symlink(&real, &alias).expect("link");
        let named = host_id(&alias).expect("a name");
        assert_eq!(Some(named.as_str()), real.to_str(), "links are resolved");
        assert_eq!(host_id(&real), Some(named));
        assert_eq!(host_id(&dir.join("missing.sock")), None);
        let raw = dir.join(std::ffi::OsStr::from_bytes(b"\xff.sock"));
        std::fs::write(&raw, b"").expect("file");
        assert_eq!(host_id(&raw), None, "no lossy name");
        let deep = (0..8).fold(dir.clone(), |p, _| p.join("d".repeat(20)));
        std::fs::create_dir_all(&deep).expect("deep");
        std::fs::write(deep.join("s.sock"), b"").expect("file");
        assert_eq!(
            host_id(&deep.join("s.sock")),
            None,
            "too long to connect to"
        );
        std::fs::remove_dir_all(&dir).expect("cleanup");
    }

    use std::ffi::OsString;

    use rusty_mux_core::{BlockId, InputMode, SessionId, Size, WindowId};
    use rusty_mux_proto::{Entry, Message};
    use rusty_uuid::Uuid;

    use super::{Follow, anchor, create_unique, first_block, forwarded, saved_name};
    #[test]
    fn a_download_is_saved_under_the_last_part_of_the_servers_path() {
        assert_eq!(saved_name("/home/me/a b.txt").as_deref(), Some("a b.txt"));
        assert_eq!(saved_name("C:\\dev\\x.log").as_deref(), Some("x.log"));
        assert_eq!(saved_name("C:x").as_deref(), None, "a drive-relative name");
        assert_eq!(saved_name("dir\\x.log").as_deref(), Some("x.log"));
        assert_eq!(saved_name("x").as_deref(), Some("x"));
        for bad in ["", "/", "/a/", "..", "/a/..", "."] {
            assert_eq!(saved_name(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_taken_name_gets_a_number_and_nothing_is_replaced() {
        let dir = std::env::temp_dir().join(format!("wheelhouse-uniq-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("mkdir");
        let (_, first) = create_unique(&dir, "f.txt").expect("first");
        std::fs::write(&first, b"keep").expect("write");
        let (_, second) = create_unique(&dir, "f.txt").expect("second");
        assert_eq!(second.file_name().and_then(|n| n.to_str()), Some("f.txt-1"));
        assert_eq!(std::fs::read(&first).expect("read"), b"keep");
        std::fs::remove_dir_all(&dir).expect("cleanup");
    }

    #[test]
    fn a_lease_change_while_the_explorer_starts_is_delivered_after_it() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::{Arc, Mutex};
        let lease = Arc::new(AtomicBool::new(false));
        let seen = Arc::new(Mutex::new(Vec::new()));
        let follow = Arc::new(Follow::default());
        let mut grant = None;
        let started = follow.attach(
            || (lease.load(Ordering::SeqCst), 0),
            |held, _| {
                // The grant lands after the start read the lease and
                // before its hook is installed.
                lease.store(true, Ordering::SeqCst);
                let (f, l) = (Arc::clone(&follow), Arc::clone(&lease));
                grant = Some(std::thread::spawn(move || {
                    f.notify(|| (l.load(Ordering::SeqCst), 0));
                }));
                let seen = Arc::clone(&seen);
                (
                    held,
                    Box::new(move |held, _| seen.lock().unwrap().push(held)) as super::Holding,
                )
            },
        );
        grant.expect("spawned").join().expect("joined");
        assert!(!started, "the start saw the lease before the grant");
        assert_eq!(*seen.lock().unwrap(), [true], "the grant reaches the hook");
    }

    #[test]
    fn a_lease_change_before_the_start_is_read_by_it() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let lease = AtomicBool::new(false);
        let follow = Follow::default();
        lease.store(true, Ordering::SeqCst);
        follow.notify(|| (lease.load(Ordering::SeqCst), 0));
        let held = follow.attach(
            || (lease.load(Ordering::SeqCst), 0),
            |held, _| (held, Box::new(|_, _| ()) as super::Holding),
        );
        assert!(held);
    }

    fn args(list: &[&str]) -> Vec<OsString> {
        list.iter().map(OsString::from).collect()
    }

    #[cfg(unix)]
    #[test]
    fn a_write_that_stalls_lets_the_connection_go_and_is_not_retried() {
        use std::io::{ErrorKind, Read, Write};
        let (mut a, mut b) = std::os::unix::net::UnixStream::pair().expect("pair");
        a.set_write_timeout(Some(std::time::Duration::from_millis(50)))
            .expect("timeout");
        // Nobody reads `b`: the buffer fills and the write stalls part-way.
        let stalled = a.write_all(&vec![7u8; 64 << 20]);
        assert_eq!(
            stalled.as_ref().err().map(|e| e.kind()),
            Some(ErrorKind::WouldBlock)
        );
        let kind = super::drop_on_failure(&a, stalled)
            .expect_err("failed")
            .kind();
        assert_eq!(kind, ErrorKind::BrokenPipe, "not a kind to retry");
        // The peer reads what was written, then the end of the connection.
        let mut rest = Vec::new();
        b.read_to_end(&mut rest).expect("ends");
        assert!(!rest.is_empty() && rest.len() < 64 << 20, "a partial frame");
        assert_eq!(super::drop_on_failure(&a, Ok(3)).expect("kept"), 3);
    }

    #[cfg(unix)]
    #[test]
    fn a_control_write_is_bounded_short_and_a_stalled_one_lets_the_connection_go() {
        use std::time::Instant;
        let (a, _b) = std::os::unix::net::UnixStream::pair().expect("pair");
        super::bound_control(&a);
        let wait = a.write_timeout().expect("get").expect("bounded");
        assert_eq!(wait, super::CONTROL_WRITE_WAIT);
        assert!(wait < super::WRITE_WAIT, "shorter than a pane's bound");
        // Nobody reads `_b`: the write stalls at the (here shortened) bound.
        a.set_write_timeout(Some(Duration::from_millis(50)))
            .expect("timeout");
        let mut control = super::Conn::new(a);
        let big = Message::Text {
            req: 1,
            text: "x".repeat(256 << 10),
        };
        let began = Instant::now();
        // The socket's buffer fills, then one write stalls.
        let stalled = (0..1000)
            .find_map(|_| super::send_control(&mut control, &big).err())
            .expect("a write stalls");
        assert!(
            began.elapsed() < Duration::from_secs(5),
            "returned at the bound"
        );
        assert_eq!(stalled.kind(), std::io::ErrorKind::BrokenPipe);
    }

    #[cfg(unix)]
    #[test]
    fn writes_to_the_server_are_bounded_and_chunk_sizes_counted() {
        let (a, _b) = std::os::unix::net::UnixStream::pair().expect("pair");
        assert_eq!(a.write_timeout().expect("get"), None);
        super::bound_writes(&a).expect("bound");
        assert_eq!(a.write_timeout().expect("get"), Some(super::WRITE_WAIT));
        let data = vec![(
            "data".to_owned(),
            rusty_mux_proto::schema::Value::Bytes(vec![0; 7]),
        )];
        assert_eq!(super::chunk_len(&data), 7);
        assert_eq!(super::chunk_len(&[]), 0);
    }

    #[test]
    fn a_new_window_keeps_the_renderer_config_and_profile_but_not_the_target() {
        let given = args(&[
            "--gpu",
            "--config",
            "a.toml",
            "--profile=work",
            "--cwd",
            "--gpu",
            "/run/mux.sock",
            "--",
            "vim",
        ]);
        assert_eq!(
            forwarded(given.into_iter()),
            args(&["--gpu", "--config", "a.toml", "--profile=work"])
        );
    }

    fn entry(entry: Entry) -> Message {
        Message::Entry { req: 1, entry }
    }

    fn window(window: WindowId, session: SessionId) -> Message {
        laid(window, session, None)
    }

    fn laid(window: WindowId, session: SessionId, shown: Option<BlockId>) -> Message {
        entry(Entry::Window {
            window,
            session,
            name: String::new(),
            layout: shown.map(rusty_mux_core::Layout::Block),
            zoomed: None,
            focused: None,
        })
    }

    fn block(block: BlockId, window: WindowId) -> Message {
        entry(Entry::Block {
            block,
            window,
            size: Size::new(80, 24).expect("a size"),
            holder: None,
            title: String::new(),
            name: String::new(),
            owner: None,
            input: InputMode::Open,
            exited: false,
        })
    }

    #[test]
    fn a_new_window_opens_the_active_window_else_the_first_one_with_a_block() {
        let s = SessionId::from_uuid(Uuid::new_v4());
        let [w1, w2] = [(); 2].map(|_| WindowId::from_uuid(Uuid::new_v4()));
        let b = BlockId::from_uuid(Uuid::new_v4());
        let session = |active| {
            entry(Entry::Session {
                session: s,
                name: "s".into(),
                active,
                generated: false,
            })
        };
        // The first window is empty: the block in the second is found.
        let list = [
            session(None),
            window(w1, s),
            laid(w2, s, Some(b)),
            block(b, w2),
        ];
        assert_eq!(first_block(&list, s), Some(b));
        // With an active window, that one's block comes first.
        let other = BlockId::from_uuid(Uuid::new_v4());
        let list = [
            session(Some(w2)),
            laid(w1, s, Some(other)),
            laid(w2, s, Some(b)),
            block(other, w1),
            block(b, w2),
        ];
        assert_eq!(first_block(&list, s), Some(b));
        // A detached block is skipped for a laid-out one in another window.
        let list = [
            session(Some(w1)),
            laid(w1, s, None),
            block(other, w1),
            laid(w2, s, Some(b)),
            block(b, w2),
        ];
        assert_eq!(first_block(&list, s), Some(b));
        // Floats are no block to show: a tile beside them is, floats alone are not.
        let float = |window, block| {
            entry(Entry::Floats {
                window,
                floats: vec![rusty_mux_core::Float {
                    block,
                    at: rusty_mux_core::FloatRect::new(10, 10, 40, 40).expect("a float"),
                }],
            })
        };
        let list = [
            session(None),
            laid(w1, s, Some(b)),
            float(w1, other),
            block(b, w1),
            block(other, w1),
        ];
        assert_eq!(first_block(&list, s), Some(b), "mixed");
        let list = [
            session(None),
            window(w1, s),
            float(w1, other),
            block(other, w1),
        ];
        assert_eq!(first_block(&list, s), None, "floats only");
        // No block anywhere.
        assert_eq!(first_block(&[session(None), window(w1, s)], s), None);
    }

    fn blocks() -> [BlockId; 3] {
        std::array::from_fn(|_| BlockId::from_uuid(Uuid::new_v4()))
    }

    #[test]
    fn a_reattached_block_goes_beside_the_focused_tile() {
        let b = blocks();
        assert_eq!(anchor(&[b[0], b[1]], Some(b[1])), Some(b[1]));
    }

    #[test]
    fn a_focused_float_is_no_anchor_the_first_tile_is() {
        let b = blocks();
        assert_eq!(anchor(&[b[0], b[1]], Some(b[2])), Some(b[0]));
        assert_eq!(anchor(&[b[0]], None), Some(b[0]), "no focus at all");
    }

    #[test]
    fn a_window_with_no_tile_has_no_anchor() {
        let b = blocks();
        assert_eq!(anchor(&[], Some(b[0])), None, "floats alone");
        assert_eq!(anchor(&[], None), None);
    }

    /// Switching to a session of another host (C58 3c) against real servers.
    #[cfg(target_os = "linux")]
    mod switch_on {
        use std::collections::HashMap;
        use std::path::{Path, PathBuf};
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        use std::time::Duration;

        use rusty_mux_client::stop::Stop;
        use rusty_mux_server::{Config, ConsoleHost, serve};
        use rusty_term::gui::source::Source;
        use rusty_tokio::io::UnixListener;
        use rusty_tokio::{Builder, LocalOptions};

        use super::super::{Attached, Start, attach, attach_with, reattach};
        use crate::hub::{Dial, Fail, Hosts, Listed, Reach};

        const PATIENCE: Duration = Duration::from_secs(20);

        /// Starts a server running `/bin/sh` on a fresh socket.
        fn start_server() -> PathBuf {
            use std::sync::atomic::AtomicUsize;
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir()
                .join(format!("wheelhouse-switch-{}-{n}.sock", std::process::id()));
            let config = Config {
                program: "/bin/sh".into(),
                args: Vec::new(),
                cwd: "/".into(),
                console_host: ConsoleHost::default(),
                state_dir: None,
                protected: Default::default(),
                git_bases: Default::default(),
                park_after: None,
                plugins: Default::default(),
                controls: Default::default(),
                grapheme_clustering: false,
                config_file: None,
            };
            let (ready_tx, ready_rx) = std::sync::mpsc::channel();
            let bind = path.clone();
            std::thread::spawn(move || {
                let runtime = Builder::new_current_thread()
                    .build_local(&LocalOptions::default())
                    .expect("runtime");
                runtime.block_on(async move {
                    let listener = UnixListener::bind(&bind).expect("bind");
                    ready_tx.send(()).expect("ready");
                    serve(listener, config).await.expect("serve");
                });
            });
            ready_rx.recv_timeout(PATIENCE).expect("server bound");
            path
        }

        /// Reaches the hosts it knows by their sockets; any other is down.
        struct Known(HashMap<String, PathBuf>);

        impl Dial for Known {
            fn list(&self, _: &str, _: &Stop) -> Result<Vec<Listed>, Fail> {
                Ok(Vec::new())
            }

            fn reach(&self, name: &str, _: &Stop) -> Result<Reach, Fail> {
                let socket = self.0.get(name).cloned().ok_or(Fail::Down)?;
                Ok(Reach {
                    socket,
                    keep: Box::new(()),
                })
            }
        }

        /// A window on `home`, listing `home` and `far` as hosts.
        fn window(home: &Path, far: &Path) -> (Attached, Arc<dyn Dial>) {
            let dial: Arc<dyn Dial> = Arc::new(Known(HashMap::from([
                ("home".to_owned(), home.to_path_buf()),
                ("far".to_owned(), far.to_path_buf()),
            ])));
            let start = Start {
                hosts: Some(Hosts {
                    names: vec!["home".into(), "far".into()],
                    current: Some("home".into()),
                    dial: Arc::clone(&dial),
                }),
                ..Start::default()
            };
            let attached = attach_with(home, None, start).expect("attach home");
            (attached, dial)
        }

        /// A new pick's serial, as `switch_on` takes one.
        fn pick(attached: &Attached) -> u64 {
            attached.source.0.latest.fetch_add(1, Ordering::SeqCst) + 1
        }

        #[test]
        fn a_session_of_another_host_is_attached_there_past_the_keys_given_out() {
            let (home, far) = (start_server(), start_server());
            let there = attach(&far, None).expect("a session on far");
            let (here, dial) = window(&home, &far);
            let serial = pick(&here);
            let moved = reattach(&here.source.0, dial.as_ref(), "far", there.block, serial)
                .expect("far answers")
                .expect("the newest pick");
            assert_eq!(moved.block, there.block);
            assert!(moved.focus >= serial << 32, "keys start past the old ones");
            let state = moved.source.s();
            assert!(state.far, "another host's folders are not checked here");
            assert!(Arc::ptr_eq(&state.hub, &here.source.s().hub), "one hub");
        }

        /// Polls `ok` for up to [`PATIENCE`].
        fn within(what: &str, ok: impl Fn() -> bool) {
            let by = std::time::Instant::now() + PATIENCE;
            while !ok() {
                assert!(std::time::Instant::now() < by, "{what}");
                std::thread::sleep(Duration::from_millis(50));
            }
        }

        /// A pane on `home`'s `block`, of a state whose retirement is `retired`.
        fn open_pane(
            home: &Path,
            block: rusty_mux_core::BlockId,
            retired: &Arc<AtomicBool>,
        ) -> Result<
            (
                super::super::PaneWriter,
                std::sync::mpsc::Receiver<super::super::Feed>,
            ),
            String,
        > {
            let takeovers = Arc::default();
            super::super::Block::open(
                home,
                super::super::Shared {
                    takeovers: &takeovers,
                    retired,
                },
                block,
                (80, 24),
            )
        }

        /// A socket that forwards to `real` and counts the connections made
        /// to it, a fixture's own count of requests reaching a server. While
        /// `mute` is set, a connection is taken and never answered.
        fn counting_proxy(
            real: &Path,
        ) -> (PathBuf, Arc<AtomicUsize>, Arc<AtomicBool>, Arc<AtomicUsize>) {
            use std::io::{Read, Write, copy};
            use std::os::unix::net::{UnixListener, UnixStream};
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let path = std::env::temp_dir().join(format!(
                "wheelhouse-proxy-{}-{}.sock",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            let listener = UnixListener::bind(&path).expect("bind proxy");
            let (count, mute) = (
                Arc::new(AtomicUsize::new(0)),
                Arc::new(AtomicBool::new(false)),
            );
            let up = Arc::new(AtomicUsize::new(0));
            let (n, m, real, u) = (
                Arc::clone(&count),
                Arc::clone(&mute),
                real.to_path_buf(),
                Arc::clone(&up),
            );
            std::thread::spawn(move || {
                let mut held = Vec::new();
                for client in listener.incoming().flatten() {
                    n.fetch_add(1, Ordering::SeqCst);
                    if m.load(Ordering::SeqCst) {
                        held.push(client);
                        continue;
                    }
                    let Ok(server) = UnixStream::connect(&real) else {
                        continue;
                    };
                    let (mut c1, mut s1) = (
                        client.try_clone().expect("c"),
                        server.try_clone().expect("s"),
                    );
                    let u = Arc::clone(&u);
                    std::thread::spawn(move || {
                        // Client to server: the bytes are the requests made.
                        let mut buf = [0u8; 4096];
                        while let Ok(n @ 1..) = c1.read(&mut buf) {
                            u.fetch_add(n, Ordering::SeqCst);
                            if s1.write_all(&buf[..n]).is_err() {
                                break;
                            }
                        }
                    });
                    let (mut c2, mut s2) = (client, server);
                    std::thread::spawn(move || {
                        let _ = copy(&mut s2, &mut c2);
                    });
                }
            });
            (path, count, mute, up)
        }

        /// Reads `feed` until it is disconnected, not merely quiet.
        fn ends(feed: &std::sync::mpsc::Receiver<super::super::Feed>, what: &str) {
            use std::sync::mpsc::RecvTimeoutError::{Disconnected, Timeout};
            let by = std::time::Instant::now() + Duration::from_secs(5);
            loop {
                match feed.recv_timeout(Duration::from_millis(100)) {
                    Err(Disconnected) => return,
                    Ok(_) => {}
                    Err(Timeout) => assert!(std::time::Instant::now() < by, "{what}"),
                }
            }
        }

        #[test]
        fn an_open_asked_on_a_host_since_left_reaches_no_other_host_and_takes_no_lease() {
            let (home, far) = (start_server(), start_server());
            let (far_proxy, far_count, _, _) = counting_proxy(&far);
            let a = attach(&home, None).expect("host A");
            let b = attach(&far_proxy, None).expect("host B");
            let (state_a, state_b) = (a.source.s(), b.source.s());
            let key = a.focus;
            // The window asked on A; A is left (retired) before the worker
            // runs, and B is the host shown now.
            super::super::retire_flag(&state_a.dead);
            let before = far_count.load(Ordering::SeqCst);
            let late =
                super::super::open_on(&state_a, &super::super::attachment(&state_a), key, 80, 24);
            assert!(late.is_err(), "the retired host opens nothing");
            assert!(state_a.shown().blocks.is_empty(), "nothing published on A");
            assert!(state_b.shown().blocks.is_empty(), "nothing published on B");
            assert_eq!(
                far_count.load(Ordering::SeqCst),
                before,
                "B's server was asked nothing"
            );
            // A fresh ask on B opens as before.
            let fresh = super::super::open_on(
                &state_b,
                &super::super::attachment(&state_b),
                b.focus,
                80,
                24,
            );
            assert!(fresh.is_ok(), "{:?}", fresh.err());
            assert!(state_b.shown().blocks.contains_key(&b.focus));
        }

        #[test]
        fn an_open_asked_before_a_fresh_attachment_does_not_replace_the_new_pane() {
            let real = start_server();
            let attached = attach(&real, None).expect("a session");
            let key = attached.focus;
            let state = attached.source.s();
            let old = super::super::attachment(&state);
            // The replacement opens in the attachment that follows a Retry.
            super::super::begin_fresh(&state);
            let new = super::super::attachment(&state);
            let replacement = super::super::open_on(&state, &new, key, 80, 24).expect("opens");
            let kept = state.shown().blocks.get(&key).cloned();
            // The old ask's handshake finishes after: it publishes nothing.
            let late = super::super::open_on(&state, &old, key, 80, 24);
            assert!(late.is_err(), "the earlier attachment's ask is refused");
            let now = state.shown().blocks.get(&key).cloned();
            assert!(
                now.as_ref()
                    .is_some_and(|n| kept.as_ref().is_some_and(|k| n.ptr_eq(k))),
                "the replacement is still the tracked pane"
            );
            drop(replacement);
        }

        #[test]
        fn a_fresh_attachment_waits_for_an_open_in_its_admission_and_refuses_the_next() {
            let real = start_server();
            let attached = attach(&real, None).expect("a session");
            let key = attached.focus;
            let state = attached.source.s();
            let old = super::super::attachment(&state);
            // An open is inside its admission check, holding the lock its
            // publication and lease ask are made under.
            let admission = state.shown();
            let (began, began_rx) = std::sync::mpsc::channel();
            let moved = Arc::clone(&state);
            let fresh = std::thread::spawn(move || {
                super::super::begin_fresh(&moved);
                let _ = began.send(());
            });
            assert!(
                began_rx.recv_timeout(Duration::from_millis(300)).is_err(),
                "the attachment waits for the admission in flight"
            );
            assert!(!old.load(Ordering::SeqCst), "not yet retired");
            drop(admission);
            began_rx.recv_timeout(PATIENCE).expect("then it goes ahead");
            fresh.join().expect("joined");
            // The next open of the old attachment is refused.
            assert!(old.load(Ordering::SeqCst), "then retired");
            let late = super::super::open_on(&state, &old, key, 80, 24);
            assert!(late.is_err());
            assert!(state.shown().blocks.is_empty(), "no pane, no lease asked");
        }

        /// Waits until the bytes sent to the server stop changing.
        fn settled(up: &AtomicUsize) -> usize {
            let by = std::time::Instant::now() + PATIENCE;
            let mut last = up.load(Ordering::SeqCst);
            loop {
                assert!(std::time::Instant::now() < by, "the bytes never settle");
                std::thread::sleep(Duration::from_millis(300));
                let now = up.load(Ordering::SeqCst);
                if now == last {
                    return now;
                }
                last = now;
            }
        }

        #[test]
        fn a_pane_of_a_replaced_attachment_asks_the_server_for_no_lease() {
            let real = start_server();
            let (proxy, _, _, up) = counting_proxy(&real);
            let attached = attach(&proxy, None).expect("a session");
            let key = attached.focus;
            let state = attached.source.s();
            let weak = |state: &Arc<super::super::State>| {
                state
                    .shown()
                    .blocks
                    .get(&key)
                    .and_then(std::sync::Weak::upgrade)
                    .expect("published")
            };
            // Admitted in the attachment it was asked in, lease not held.
            let old = super::super::attachment(&state);
            let _io = super::super::open_on(&state, &old, key, 80, 24).expect("opens");
            let stale = weak(&state);
            stale.want_lease(false);
            settled(&up);
            super::super::begin_fresh(&state);
            // Positive control: the same ask, from a pane of the new
            // attachment, does reach the server over its connection.
            let new = super::super::attachment(&state);
            let _io2 = super::super::open_on(&state, &new, key, 80, 24).expect("opens");
            let fresh = weak(&state);
            fresh.want_lease(false);
            let quiet = settled(&up);
            fresh.want_lease(true);
            assert!(
                settled(&up) > quiet,
                "a live pane's ask is seen on the wire"
            );
            // The old pane's ask, after the switch, is not.
            let before = settled(&up);
            stale.want_lease(true);
            assert_eq!(settled(&up), before, "no lease request from the old pane");
        }

        #[test]
        fn the_window_focus_never_waits_on_a_lease_apply_and_the_latest_focus_wins() {
            let real = start_server();
            let attached = attach(&real, None).expect("a session");
            let key = attached.focus;
            let state = attached.source.s();
            let attachment = super::super::attachment(&state);
            let _io = super::super::open_on(&state, &attachment, key, 80, 24).expect("opens");
            let block = state
                .shown()
                .blocks
                .get(&key)
                .and_then(std::sync::Weak::upgrade)
                .expect("published");
            // An apply is stalled mid-write, holding the lease lock.
            block.applying.store(true, Ordering::SeqCst);
            let stalled = block.lease();
            let (done, done_rx) = std::sync::mpsc::channel();
            let moved = Arc::clone(&state);
            std::thread::spawn(move || {
                moved.focus(key);
                moved.focus(u64::MAX);
                let _ = done.send(());
            });
            done_rx
                .recv_timeout(PATIENCE)
                .expect("focus returns while an apply is stalled");
            assert!(!block.wanted.load(Ordering::SeqCst), "the latest focus won");
            assert!(block.stale.load(Ordering::SeqCst), "left to the apply");
            // The stalled apply ends, reads the latest want, and is done.
            drop(stalled);
            block.applying.store(false, Ordering::SeqCst);
            block.apply_wanted();
            assert!(!block.lease().held, "the lease follows the latest focus");
        }

        #[test]
        fn the_opener_owns_the_first_lease_apply_and_a_focus_in_between_wins() {
            let real = start_server();
            let (proxy, _, _, up) = counting_proxy(&real);
            let attached = attach(&proxy, None).expect("a session");
            let key = attached.focus;
            let state = attached.source.s();
            // The pane is focused when it is published.
            state.shown().focus = Some(key);
            let quiet = settled(&up);
            let attachment = super::super::attachment(&state);
            // Published, its first apply not yet made: the barrier.
            let (block, _io) =
                super::super::admit(&state, &attachment, key, 80, 24).expect("published");
            assert!(block.applying.load(Ordering::SeqCst), "the opener owns it");
            let opened = settled(&up);
            // The window moves the focus to another pane now.
            state.focus(u64::MAX);
            assert_eq!(settled(&up), opened, "the window's focus applied nothing");
            assert!(
                !block.wanted.load(Ordering::SeqCst),
                "the newest focus is wanted"
            );
            // The opener's apply follows and applies the newest: no acquire.
            block.apply_owned();
            assert!(!block.lease().held, "the lease was never taken");
            assert!(!block.applying.load(Ordering::SeqCst));
            // Positive control: a wanted lease does reach the wire.
            block.want_lease(true);
            assert!(
                settled(&up) > opened.max(quiet),
                "an acquire is seen on the wire"
            );
        }

        #[test]
        fn a_sync_after_a_fresh_attachment_is_not_sent_and_a_live_one_is() {
            let real = start_server();
            let (proxy, _, _, up) = counting_proxy(&real);
            let attached = attach(&proxy, None).expect("a session");
            let state = attached.source.s();
            let quiet = settled(&up);
            state.send_if(|| false, |req| super::super::Message::Sync { req });
            assert_eq!(settled(&up), quiet, "nothing sent when not live");
            state.send_if(|| true, |req| super::super::Message::Sync { req });
            assert!(settled(&up) > quiet, "a live one is sent");
        }

        #[test]
        fn a_pane_retired_before_its_retry_asks_the_server_nothing() {
            let real = start_server();
            let (proxy, count, _, _) = counting_proxy(&real);
            let attached = attach(&proxy, None).expect("a session");
            let retired = Arc::new(AtomicBool::new(false));
            let (pane, feed) = open_pane(&proxy, attached.block, &retired).expect("a pane");
            let block = Arc::clone(&pane.0);
            block.want_lease(true);
            within("the lease is held", || block.lease().held);
            let before = count.load(Ordering::SeqCst);
            super::super::retire_flag(&retired);
            let _ = super::super::lock(&block.stream).shutdown(std::net::Shutdown::Both);
            ends(&feed, "the pane's feed ends");
            assert_eq!(
                count.load(Ordering::SeqCst),
                before,
                "no request reached the server"
            );
            assert_eq!(block.conn_gen.load(Ordering::SeqCst), 0);
            assert!(!block.lease().held);
        }

        #[test]
        fn a_retirement_during_the_panes_handshake_cancels_it_and_installs_nothing() {
            let real = start_server();
            let (proxy, count, mute, _) = counting_proxy(&real);
            let attached = attach(&proxy, None).expect("a session");
            let retired = Arc::new(AtomicBool::new(false));
            let (pane, feed) = open_pane(&proxy, attached.block, &retired).expect("a pane");
            let block = Arc::clone(&pane.0);
            block.want_lease(true);
            within("the lease is held", || block.lease().held);
            let before = count.load(Ordering::SeqCst);
            // The next handshake is taken and never answered.
            mute.store(true, Ordering::SeqCst);
            let _ = super::super::lock(&block.stream).shutdown(std::net::Shutdown::Both);
            within("the handshake is admitted", || {
                count.load(Ordering::SeqCst) == before + 1
            });
            super::super::retire_flag(&retired);
            // Well before the handshake's own 10 s.
            ends(&feed, "the handshake is cancelled and the pane ends");
            assert_eq!(
                block.conn_gen.load(Ordering::SeqCst),
                0,
                "nothing installed"
            );
        }

        #[test]
        fn a_revival_queued_before_the_retirement_is_not_activated() {
            let (_, block, control, _) = held_pane();
            let (queue, queued) = std::sync::mpsc::channel();
            queue.send(control().conn).expect("queued");
            block.retired.store(true, Ordering::Release);
            assert!(
                block.recover(&queued).is_none(),
                "the queued revival is dropped"
            );
            // And one arriving later is turned away where it is installed.
            let before = block.conn_gen.load(Ordering::SeqCst);
            block.revive(control());
            assert_eq!(
                block.conn_gen.load(Ordering::SeqCst),
                before,
                "not installed"
            );
        }

        #[test]
        fn a_retired_pane_asks_for_no_lease() {
            let (_, block, _, up) = held_pane();
            block.lost(0);
            assert!(!block.lease().held);
            std::thread::sleep(Duration::from_millis(300));
            block.retired.store(true, Ordering::SeqCst);
            let sent = up.load(Ordering::SeqCst);
            block.want_lease(false);
            block.want_lease(true);
            std::thread::sleep(Duration::from_millis(300));
            assert_eq!(up.load(Ordering::SeqCst), sent, "the server saw no request");
        }

        #[test]
        fn a_retirement_between_the_revivals_check_and_its_install_sends_no_lease_ask() {
            let (_, block, control, up) = held_pane();
            let opened = control();
            let flag = Arc::clone(&block.retired);
            *super::super::lock(&block.between) =
                Some(Box::new(move || super::super::retire_flag(&flag)));
            std::thread::sleep(Duration::from_millis(300));
            let sent = up.load(Ordering::SeqCst);
            // Passes the check, is retired, then installs.
            block.revive(opened);
            assert_eq!(
                block.conn_gen.load(Ordering::SeqCst),
                1,
                "installed locally"
            );
            std::thread::sleep(Duration::from_millis(300));
            assert_eq!(up.load(Ordering::SeqCst), sent, "the server saw no request");
            assert!(!block.lease().held);
        }

        #[test]
        fn a_lease_ask_waiting_for_the_writer_is_not_written_once_the_host_is_retired() {
            let real = start_server();
            let (proxy, _, _, up) = counting_proxy(&real);
            let attached = attach(&proxy, None).expect("a session");
            let retired = Arc::new(AtomicBool::new(false));
            let (pane, _feed) = open_pane(&proxy, attached.block, &retired).expect("a pane");
            let block = Arc::clone(&pane.0);
            block.want_lease(true);
            within("the lease is held", || block.lease().held);
            block.lost(0);
            std::thread::sleep(Duration::from_millis(300));
            let before = up.load(Ordering::SeqCst);
            // The writer is busy: the ask passes the flag, then waits.
            let writer = block.conn.lock().unwrap();
            let asker = Arc::clone(&block);
            let ask = std::thread::spawn(move || asker.want_lease(true));
            std::thread::sleep(Duration::from_millis(300));
            super::super::retire_flag(&retired);
            drop(writer);
            ask.join().expect("joined");
            std::thread::sleep(Duration::from_millis(300));
            assert_eq!(
                up.load(Ordering::SeqCst),
                before,
                "the server saw no request"
            );
        }

        #[test]
        fn a_lease_ask_waiting_for_the_stream_is_not_written_once_the_host_is_retired() {
            let real = start_server();
            let (proxy, _, _, up) = counting_proxy(&real);
            let attached = attach(&proxy, None).expect("a session");
            let retired = Arc::new(AtomicBool::new(false));
            let (pane, _feed) = open_pane(&proxy, attached.block, &retired).expect("a pane");
            let block = Arc::clone(&pane.0);
            block.want_lease(true);
            within("the lease is held", || block.lease().held);
            block.lost(0);
            std::thread::sleep(Duration::from_millis(300));
            let before = up.load(Ordering::SeqCst);
            // The ask has the writer but waits for the stream.
            let stream = super::super::lock(&block.stream);
            let asker = Arc::clone(&block);
            let ask = std::thread::spawn(move || asker.want_lease(true));
            std::thread::sleep(Duration::from_millis(300));
            super::super::retire_flag(&retired);
            drop(stream);
            ask.join().expect("joined");
            std::thread::sleep(Duration::from_millis(300));
            assert_eq!(
                up.load(Ordering::SeqCst),
                before,
                "the server saw no request"
            );
        }

        #[test]
        fn a_retired_pane_sends_no_resize() {
            let real = start_server();
            let (proxy, _, _, up) = counting_proxy(&real);
            let attached = attach(&proxy, None).expect("a session");
            let retired = Arc::new(AtomicBool::new(false));
            let (pane, _feed) = open_pane(&proxy, attached.block, &retired).expect("a pane");
            let block = Arc::clone(&pane.0);
            block.want_lease(true);
            within("the lease is held", || block.lease().held);
            std::thread::sleep(Duration::from_millis(300));
            let before = up.load(Ordering::SeqCst);
            super::super::retire_flag(&retired);
            // Held, and the size last asked for is not its place: a resize.
            block.update(|lease, _| lease.sizing = None);
            std::thread::sleep(Duration::from_millis(300));
            assert_eq!(
                up.load(Ordering::SeqCst),
                before,
                "the server saw no request"
            );
        }

        #[test]
        fn a_control_recovery_retired_behind_the_takeover_lock_asks_the_server_nothing() {
            let real = start_server();
            let (proxy, count, _, _) = counting_proxy(&real);
            let mut here = attach(&proxy, None).expect("a session");
            let state = here.source.s();
            let before = count.load(Ordering::SeqCst);
            let held = Arc::clone(&state.takeovers);
            let one = held.lock().unwrap();
            let worker = std::thread::spawn(move || {
                let taken = here.events.take_over();
                (here, taken)
            });
            // Waiting for the lock; the window moves to another host.
            std::thread::sleep(Duration::from_millis(300));
            super::super::retire(&state);
            drop(one);
            let (_here, taken) = worker.join().expect("joined");
            assert!(matches!(
                taken,
                Err(rusty_mux_client::attach::Missed::Dropped)
            ));
            assert_eq!(
                count.load(Ordering::SeqCst),
                before,
                "no request reached the server"
            );
        }

        #[test]
        fn a_pane_whose_own_connection_drops_is_disconnected_then_recovers() {
            let home = start_server();
            let attached = attach(&home, None).expect("a session");
            let (pane, feed) =
                open_pane(&home, attached.block, &Default::default()).expect("a pane connection");
            let block = Arc::clone(&pane.0);
            block.want_lease(true);
            within("the lease is held", || block.lease().held);
            // Only this pane's socket goes; the control connection stays up.
            let _ = super::super::lock(&block.stream).shutdown(std::net::Shutdown::Both);
            within("the lost lease is seen", || !block.lease().held);
            assert_eq!(block.lease().lost, 1, "the loss is counted");
            within("the pane is on a new connection", || {
                block.conn_gen.load(Ordering::SeqCst) == 1
            });
            within("the lease is held again", || block.lease().held);
            // The window was told: down while it lasted, back after. Read
            // until both have come, within a finite wait.
            let mut told = Vec::new();
            let by = std::time::Instant::now() + PATIENCE;
            while told.len() < 2 {
                assert!(std::time::Instant::now() < by, "told so far: {told:?}");
                if let Ok(super::super::Feed::Offline(down)) =
                    feed.recv_timeout(Duration::from_millis(100))
                {
                    told.push(down);
                }
            }
            assert_eq!(
                told,
                [true, false],
                "the header says reconnecting, then clears"
            );
        }

        /// A pane on a fresh server holding the lease, and how a control
        /// connection's recovery takes it over.
        fn held_pane() -> (
            PathBuf,
            Arc<super::super::Block>,
            impl Fn() -> super::super::Opened,
            Arc<AtomicUsize>,
        ) {
            let real = start_server();
            let (home, _, _, up) = counting_proxy(&real);
            let attached = attach(&home, None).expect("a session");
            let (pane, feed) =
                open_pane(&home, attached.block, &Default::default()).expect("a pane connection");
            std::mem::forget(feed);
            std::mem::forget(attached);
            let block = Arc::clone(&pane.0);
            std::mem::forget(pane);
            block.want_lease(true);
            within("the lease is held", || block.lease().held);
            let (b, socket) = (Arc::clone(&block), home.clone());
            let control = move || {
                let by = std::time::Instant::now() + PATIENCE;
                let token = b.takeover().expect("a token");
                super::super::reach_with(
                    &socket,
                    b.block,
                    Some(token),
                    super::super::BLOCK,
                    false,
                    by,
                    &std::sync::atomic::AtomicBool::new(false),
                )
                .unwrap_or_else(|_| panic!("taken over"))
            };
            (home, block, control, up)
        }

        #[test]
        fn a_revival_before_the_old_reader_retires_keeps_the_new_lease_asking() {
            let (_, block, control, _) = held_pane();
            // The control connection's recovery installs the new connection
            // first (generation 1) ...
            let _ = super::super::lock(&block.stream).shutdown(std::net::Shutdown::Both);
            block.revive(control());
            // ... then the old reader gets to its loss of generation 0.
            block.lost(0);
            within("the lease is held on the new connection", || {
                block.lease().held
            });
            assert_eq!(block.conn_gen.load(Ordering::SeqCst), 1);
        }

        #[test]
        fn a_pane_waits_out_a_control_takeover_and_takes_nothing_twice() {
            let (_, block, control, _) = held_pane();
            // Control recovery has read the tokens and holds the takeover lock.
            let gate = block.takeovers.lock().unwrap();
            let _ = super::super::lock(&block.stream).shutdown(std::net::Shutdown::Both);
            within("the loss is seen", || !block.lease().held);
            // Past the pane's first retry, it has not taken over by itself.
            std::thread::sleep(Duration::from_millis(2500));
            assert_eq!(block.conn_gen.load(Ordering::SeqCst), 0, "no takeover");
            // Control resumes and revives the pane, then lets the lock go.
            block.revive(control());
            drop(gate);
            within("the lease is held again", || block.lease().held);
            std::thread::sleep(Duration::from_millis(2500));
            assert_eq!(block.conn_gen.load(Ordering::SeqCst), 1, "one takeover");
            assert!(block.lease().held, "the new lease stands");
        }

        #[test]
        fn the_host_the_window_started_on_is_not_far() {
            let (home, far) = (start_server(), start_server());
            let (here, dial) = window(&home, &far);
            let serial = pick(&here);
            let back = reattach(&here.source.0, dial.as_ref(), "home", here.block, serial)
                .expect("home answers")
                .expect("the newest pick");
            assert_eq!(back.block, here.block);
            assert!(!back.source.s().far);
        }

        #[test]
        fn an_unknown_host_or_block_is_told_and_a_stale_pick_is_dropped() {
            let (home, far) = (start_server(), start_server());
            let (here, dial) = window(&home, &far);
            let gone = reattach(
                &here.source.0,
                dial.as_ref(),
                "nowhere",
                here.block,
                pick(&here),
            );
            assert!(
                matches!(&gone, Err(why) if why.contains("nowhere")),
                "{:?}",
                gone.as_ref().map(Option::is_some)
            );
            // far is up, but the block is home's: it has no such block.
            let missing = reattach(
                &here.source.0,
                dial.as_ref(),
                "far",
                here.block,
                pick(&here),
            );
            assert!(missing.is_err());
            // A newer pick began meanwhile: the older one attaches nothing.
            let stale = pick(&here);
            pick(&here);
            let dropped = reattach(&here.source.0, dial.as_ref(), "home", here.block, stale);
            assert!(matches!(dropped, Ok(None)));
        }

        #[test]
        fn a_pick_gone_stale_is_not_installed() {
            let (home, far) = (start_server(), start_server());
            let there = attach(&far, None).expect("a session on far");
            let (here, _) = window(&home, &far);
            let cell = &here.source.0;
            let (stale, newest) = (pick(&here), pick(&here));
            let before = cell.current();
            assert!(super::super::publish(cell, stale, |_| unreachable!()).is_none());
            assert!(Arc::ptr_eq(&before, &cell.current()), "nothing moved");
            let old =
                super::super::publish(cell, newest, |cur| std::mem::replace(cur, there.source.s()))
                    .expect("the newest");
            assert!(Arc::ptr_eq(&old, &before));
        }

        #[test]
        fn a_newer_pick_waits_out_an_older_ones_publication() {
            let (home, far) = (start_server(), start_server());
            let (here, _) = window(&home, &far);
            let cell = Arc::clone(&here.source.0);
            let older = super::super::begin(&cell);
            let (inside, entered) = std::sync::mpsc::channel();
            let (release, held) = std::sync::mpsc::channel::<()>();
            let publishing = Arc::clone(&cell);
            let first = std::thread::spawn(move || {
                super::super::publish(&publishing, older, |_| {
                    inside.send(()).expect("entered");
                    held.recv().expect("released");
                })
            });
            entered
                .recv_timeout(Duration::from_secs(5))
                .expect("publishing");
            let (began, newer) = std::sync::mpsc::channel();
            let beginning = Arc::clone(&cell);
            std::thread::spawn(move || began.send(super::super::begin(&beginning)));
            // Mid-publication the newer pick cannot begin.
            assert!(newer.recv_timeout(Duration::from_millis(300)).is_err());
            release.send(()).expect("release");
            assert!(first.join().expect("older").is_some(), "it was the newest");
            let newest = newer.recv_timeout(Duration::from_secs(5)).expect("begun");
            assert_eq!(newest, older + 1);
            // Its failure, or success, now lands nowhere.
            assert!(super::super::publish(&cell, older, |_| unreachable!()).is_none());
        }

        #[test]
        fn a_stalled_old_control_link_does_not_hold_up_the_next_pick() {
            let (home, far) = (start_server(), start_server());
            let there = attach(&far, None).expect("a session on far");
            let (here, _) = window(&home, &far);
            let cell = Arc::clone(&here.source.0);
            let old = here.source.s();
            // A write to the old link stalls, holding its lock.
            let stall = Arc::clone(&old);
            let (held, stalled) = std::sync::mpsc::channel();
            let (free, freed) = std::sync::mpsc::channel::<()>();
            std::thread::spawn(move || {
                let _link = super::super::lock(&stall.control);
                held.send(()).expect("held");
                let _ = freed.recv();
            });
            stalled
                .recv_timeout(Duration::from_secs(5))
                .expect("stalled");
            let (done, finished) = std::sync::mpsc::channel();
            let moving = Arc::clone(&cell);
            let new = there.source.s();
            std::thread::spawn(move || {
                let first = super::super::begin(&moving);
                let left = super::super::publish(&moving, first, |cur| {
                    let left = std::mem::replace(cur, new);
                    super::super::retire(&left);
                    left
                });
                let second = super::super::begin(&moving);
                let _ = done.send((left.is_some(), second));
            });
            let (moved, second) = finished
                .recv_timeout(Duration::from_secs(2))
                .expect("not held up by the stalled link");
            assert!(moved && second > 1);
            assert!(old.dead.load(Ordering::Acquire));
            free.send(()).expect("free");
        }

        #[test]
        fn retiring_a_down_link_ends_its_events() {
            let (home, far) = (start_server(), start_server());
            let (mut here, _) = window(&home, &far);
            let state = here.source.s();
            let (done, ended) = std::sync::mpsc::channel();
            let live = Arc::clone(&state);
            std::thread::spawn(move || {
                let stop = here
                    .events
                    .down(&mut |_| !live.dead.load(Ordering::Acquire));
                let _ = done.send(stop);
            });
            // Parked on the banner: the state's own sender keeps it open.
            assert!(ended.recv_timeout(Duration::from_millis(300)).is_err());
            super::super::retire(&state);
            super::super::hang_up(&state);
            let stop = ended.recv_timeout(Duration::from_secs(5)).expect("ended");
            assert_eq!(stop, Some(super::super::Stop::Closed));
        }

        #[test]
        fn a_pick_of_no_listed_host_starts_nothing() {
            let (home, far) = (start_server(), start_server());
            let (here, _) = window(&home, &far);
            here.source.switch_on(9, 9);
            // No hub at all: nothing to pick from.
            let bare = attach(&far, None).expect("attach far");
            bare.source.switch_on(0, 0);
            assert_eq!(here.source.0.latest.load(Ordering::SeqCst), 0);
            assert_eq!(bare.source.0.latest.load(Ordering::SeqCst), 0);
        }
    }
}

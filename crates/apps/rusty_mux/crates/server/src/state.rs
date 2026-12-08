//! The server's state: the model, each block's PTY and grid, each client's queue.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::OsString;
use std::io;
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[cfg(target_os = "linux")]
use rusty_mux_core::TailscaleState;
use rusty_mux_core::{
    BlockId, ClientId, EntityId, Error, Event, ExitStatus, InputMode, Mux, Principal, Selection,
    Side, Size, Transport, WindowId,
};
use rusty_mux_proto::MAX_CLIPBOARD;
use rusty_mux_proto::schema::{self, CallError, Value};
use rusty_mux_proto::theme::ThemeChange;
use rusty_mux_proto::{
    AgentMeta, Code, Cursor, DatagramKey, Echo, Entry, Features, Launch, Message, Ownership,
    Program, ShowTo, Takeover, encode,
};
use rusty_mux_status::{Parts, Status};
use rusty_term_core::{AnsiParser, Grid};
use rusty_tokio::sync::mpsc::UnboundedReceiver;
use rusty_tokio::sync::{Notify, oneshot};
use rusty_tokio::task::JoinHandle;
use rusty_uuid::Uuid;

use crate::Config;
use crate::archive;
use crate::attribution;
use crate::checkpoint::validate_size;
use crate::datagram::Registry;
use crate::download;
use crate::echo::Waiting;
use crate::forward::{self, Forwards};
use crate::history::History;
use crate::keys;
use crate::listing;
use crate::outbox::Outbox;
use crate::passed::{Fd, Passed};
use crate::plugin::{self, Note};
use crate::ports;
use crate::process;
use crate::pty::{self, Process, Pty};
use crate::spool::{self, Spool};
use crate::store::{Started, Store};
use crate::terminal;
use crate::upload;

mod idle;
mod persist;
pub(crate) use idle::park_periodically;
pub(crate) use persist::save_periodically;

pub(crate) type Shared = Rc<RefCell<State>>;

/// A lease silence released: the client, its block, and the cancel of
/// the connection that served it then.
pub(crate) type Released = (ClientId, BlockId, Rc<Notify>);

/// Bytes read from a PTY per output frame.
const CHUNK: usize = 16 << 10;

/// The largest reply to a block call or `list`, in encoded bytes: half a
/// client's output budget, so a reply alone never gets a client dropped.
const REPLY_MAX: usize = crate::outbox::BUDGET / 2;
/// What a `Text` reply adds to its text: tags, request id and length prefix.
const REPLY_FRAME: usize = 64;
/// An archive record, header (under 2 KiB) and transcript, is read back in one
/// `Text` reply (`archive-show`), so the largest one must fit in it.
const _: () = assert!(terminal::BLOB_MAX as usize / 3 * 4 + 32 + REPLY_FRAME <= REPLY_MAX);
const _: () = assert!(archive::MAX_TRANSCRIPT + 2048 + REPLY_FRAME <= REPLY_MAX);

/// The program a replay block's [`Started`] names (C84 slice 2): never run,
/// it tells a restore to drop the block (the archive is not loaded at a
/// start, D339).
pub(crate) const REPLAY_PROGRAM: &str = "rusty-mux:archive-replay";

/// What a plugin block's [`Started::program`] starts with, followed by its
/// type (C66): never run, so a restored block stays read-only.
pub(crate) const PLUGIN_PROGRAM: &str = "rusty-mux:plugin:";

/// Events kept for clients that reconnect.
const HISTORY: usize = 4096;

/// Every this many [`PROCESS_POLL`]s the listening ports of every block are
/// read, and only while some client can be told of a change: a read walks
/// `/proc`.
const PORTS_EVERY: u8 = 4;

/// How often every block's foreground process group and echo mode are
/// checked, to see a job start or echo turned off that writes nothing;
/// output checks its own block at once.
const PROCESS_POLL: Duration = Duration::from_millis(500);

/// How long a client that can be taken over outlives its connection, so a
/// reconnect finds it, attachment, lease and all.
pub(crate) const ORPHAN_GRACE: Duration = Duration::from_secs(30);

/// What the server offers; a client gets the intersection with its own.
const OFFERED: Features = Features::CHECKPOINT_V6
    .union(Features::EVENT_SEQ)
    .union(Features::SYNC)
    .union(Features::INSPECT)
    .union(Features::BLOCK_CALL)
    .union(Features::STATUS)
    .union(Features::TERMINAL_EVENTS)
    .union(Features::PROGRAM_EVENTS)
    .union(Features::LAUNCH)
    .union(Features::PROCESS)
    .union(Features::CAPTURE)
    .union(Features::LABELS)
    .union(Features::LAYOUT)
    .union(Features::TAKEOVER)
    .union(Features::ECHO_ACK)
    .union(Features::IDENTITY)
    .union(Features::MORE_PROGRAM_EVENTS)
    .union(Features::ACTIVE_WINDOW)
    .union(Features::CONFIG_RELOAD)
    .union(Features::TERMINAL_CONTROL)
    .union(Features::LAYOUT_EDIT)
    .union(Features::FOCUS)
    .union(Features::SESSION_NAMES)
    .union(Features::NAME_SESSION)
    .union(Features::TERMINAL_MORE)
    .union(Features::TERMINAL_SHELL)
    .union(Features::AGENT_STATUS)
    .union(Features::TERMINAL_HISTORY)
    .union(Features::OWNERSHIP)
    .union(Features::INPUT_GATE)
    .union(Features::LEASE_REQUESTS)
    .union(Features::RERUN_REQUESTS)
    .union(Features::RERUN_SUPERVISOR)
    .union(Features::LAUNCH_KEY)
    .union(Features::SHUTDOWN)
    .union(Features::BACKGROUND_HISTORY)
    .union(Features::AGENT_LAUNCH)
    .union(Features::HOLD)
    .union(Features::SHARING)
    .union(Features::DIR_LISTING)
    .union(Features::CLIPBOARD)
    .union(Features::SHOW_SESSION)
    .union(Features::FLOATS)
    .union(Features::TERMINAL_FIND)
    .union(Features::IMAGES)
    .union(Features::AGENT_META)
    .union(Features::UPLOAD)
    .union(Features::PORT_FORWARD)
    .union(Features::ARCHIVE)
    .union(Features::ARCHIVE_REPLAY)
    .union(Features::ARCHIVE_LABEL)
    .union(Features::CLIENT_ACTIONS)
    .union(Features::KEYMAP)
    .union(Features::API_HISTORY)
    .union(Features::CLOSE_WINDOW)
    .union(UNIX_ONLY);

/// What a float edit needs: floating takes a block out of the layout, as a
/// detach does.
const FLOATS_EDIT: Features = Features::FLOATS.union(Features::LAYOUT_EDIT);

/// How long a clipboard read waits for its answer before the next one is
/// asked: a late answer would land as typed input in whatever runs next.
const CLIPBOARD_WAIT: Duration = Duration::from_secs(30);

/// The most `ShowSession` requests one client may make in [`SHOW_PERIOD`]
/// (C64): a client can't flood the windows of its account.
const SHOW_LIMIT: usize = 4;
const SHOW_PERIOD: Duration = Duration::from_secs(1);

/// The most actions one client may tell the server (C44), and the longest
/// name of one.
const ACTIONS_MAX: usize = 128;
const ACTION_NAME_MAX: usize = 64;

/// Offered on Linux only: signal and release (C76) act on a Unix process
/// group, and orch, their one client, runs there; the tailscale status
/// event (C27) comes from a `tailscaled` this server asks on Linux, and
/// `terminal.ports` (C80) reads the sockets from `/proc`; the workspace
/// call (D337) confines its walk with `openat`, which only Linux has here.
#[cfg(target_os = "linux")]
const UNIX_ONLY: Features = Features::SIGNAL_RELEASE
    .union(Features::TAILSCALE_STATUS)
    .union(Features::PORTS)
    // Downloads are read through the kernel's own account of the opened file.
    .union(Features::DOWNLOAD)
    .union(Features::WORKSPACE)
    .union(Features::WORKSPACE_STATUS)
    .union(Features::WORKSPACE_ATTRIBUTION)
    .union(Features::LAUNCH_IN_WORKSPACE);
#[cfg(not(target_os = "linux"))]
const UNIX_ONLY: Features = Features::NONE;

/// An owner whose outbox holds more than this can't be told of more
/// input, so an owner-only block refuses it (C77): half the budget, so a
/// refusal comes well before the owner is dropped.
const INPUT_REPORT_LIMIT: usize = crate::outbox::BUDGET / 2;

/// Why a request that needs a block's program is refused once there is
/// none (C76).
#[cfg(target_os = "linux")]
const EXITED: &str = "exited: the block's program is no longer running";

/// The server's clock in unix ms, which grants are given in (C77).
fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// The audit log under `config`'s state directory; `None` only when it is
/// off or there is no state directory. A log that cannot be opened now is
/// reported once and retried by later records.
fn open_audit(config: &Config) -> Option<crate::audit::Audit> {
    let dir = config
        .state_dir
        .as_ref()
        .filter(|_| config.controls.audit)?;
    let mut audit = crate::audit::Audit::new(&dir.join(crate::audit::DIR), crate::audit::MAX);
    if let Err(e) = audit.start() {
        eprintln!(
            "rusty-mux-server: no audit log in {} yet, retrying on later events: {e}",
            dir.display()
        );
    }
    Some(audit)
}

/// Fresh randomness to pick a generated session name with.
fn name_seed() -> u64 {
    let bytes = Uuid::new_v4();
    let mut seed = [0; 8];
    seed.copy_from_slice(&bytes.as_bytes()[..8]);
    u64::from_le_bytes(seed)
}

/// Fires when a block's PTY is released (C76), so a write already under
/// way gives the master up at once instead of holding it open and
/// delivering its bytes later.
#[derive(Default)]
pub(crate) struct Revoke {
    fired: Cell<bool>,
    notify: Notify,
}

impl Revoke {
    #[cfg(target_os = "linux")]
    fn fire(&self) {
        self.fired.set(true);
        self.notify.notify_waiters();
    }

    /// Resolves once the PTY is released; at once if it already was.
    pub(crate) async fn fired(&self) {
        if self.fired.get() {
            return;
        }
        self.notify.notified().await;
    }
}

/// Input to write to a PTY once the state is no longer borrowed.
pub(crate) struct PtyWrite {
    pub(crate) pty: Rc<Pty>,
    /// The block's release, which abandons this write (C76).
    pub(crate) revoke: Rc<Revoke>,
    pub(crate) data: Vec<u8>,
    /// With [`Features::ECHO_ACK`]: the block and `Input` request to
    /// [`State::written`] once the write returns.
    pub(crate) key: Option<(BlockId, u64)>,
    /// On an owner-only block: the block and writer to report the bytes
    /// for, with [`State::report_input`], once the write returns (C77).
    pub(crate) report: Option<(BlockId, ClientId)>,
}

/// What a connection must finish before it reads its next request, so
/// requests on one connection complete in order (`sync` is a fence).
pub(crate) enum Pending {
    /// A PTY write.
    Write(PtyWrite),
    /// A `reload-config` reading off this thread; resolves once it has been
    /// applied or refused and answered.
    Reload(oneshot::Receiver<()>),
}

struct BlockRt {
    /// `None` for a read-only block: one restored after a restart whose
    /// command was not run again (C45). It shows its saved screen until
    /// closed and refuses anything that needs a program.
    live: Option<Live>,
    grid: Grid,
    parser: AnsiParser,
    /// What serves clients that asked for output without Kitty pixels
    /// (C53 S2b, D620).
    lazy: rusty_term_core::kitty_lazy::LazyOutput,
    /// What the program reported with OSC 7501 and the agent's hooks
    /// with `terminal.report-status`.
    status: Status,
    /// The working directory and title last announced.
    seen: terminal::Seen,
    /// The foreground process group last announced, at first the program's;
    /// `None` where the platform tells none.
    foreground: Option<process::Foreground>,
    /// Who echoes typing, as last announced.
    echo: Echo,
    /// The listening ports last announced, as `terminal.ports` replies.
    ports: String,
    /// Keys awaiting their echo ack.
    waiting: Waiting,
    /// How the program was started: for `terminal.shell` and the store.
    started: Started,
    /// The grid changed since the store last saved it.
    unsaved: bool,
    /// Where lines evicted from the grid's scrollback go, while the
    /// server keeps state (C70).
    spool: Option<Spool>,
    /// The last [`Message::InputBatch`] number sent to the owner (C77).
    input_seq: u64,
    /// Launched with `hold` (C78): the block stays, read-only, once its
    /// program exits.
    hold: bool,
    /// Its launch passed an environment, descriptors or ownership (C75, C46),
    /// as an agent's jailed block is launched. Not known for a restored block.
    custom: bool,
    /// Who works it, as its launcher named them (D336). Stored and echoed,
    /// never acted on; not kept across a restart.
    agent: Option<AgentMeta>,
    /// The idempotency key its launch carried (D691); not kept across a
    /// restart.
    key: Option<String>,
    /// Its PTY was released (C76): read-only, with its program, if still
    /// running, left to its owner.
    released: bool,
    /// Its program was started by this server run, so what it was started
    /// as is known (not a block restored from disk, whose record cannot say
    /// who launched it).
    launched: bool,
    /// Its program has ended and been reaped, and the exit was announced:
    /// nothing of the last run is still to be heard of.
    finished: bool,
    /// How its program ended, if it did while this server watched.
    exit: Option<ExitStatus>,
    /// Its output ended and its program is being reaped: still running as
    /// far as its outcome goes, until [`State::exited`] records it.
    reaping: bool,
    /// The archive record it replays (C84 slice 2): it never had a program,
    /// is not archived again and is not kept across a restart.
    replay: Option<String>,
    /// The plugin serving it, for a block of a plugin's type (C66): the
    /// block has no PTY, so `live` stays `None`. Dropping it hangs the
    /// plugin up.
    plugin: Option<plugin::Running>,
    /// When the block was last used: output, input, a call, a resize or an
    /// attach. Idle time is counted from here (C22).
    active: Instant,
    /// Its screen, encoded, while `grid` and `parser` are stand-ins (C22).
    /// Everything that reads or writes them calls [`BlockRt::rouse`] first.
    parked: Option<idle::Parked>,
    /// When the server took the block on, as a count: the image budget
    /// drops the oldest block's images first (D395, D463). A restored block
    /// counts from its restore.
    born: u64,
}

/// A block's running program: its PTY and the task reading it.
struct Live {
    pty: Rc<Pty>,
    /// Fired on release, so pending writes drop their `pty` (C76).
    revoke: Rc<Revoke>,
    process: Process,
    /// Tells the reader a key was written, so it drains when its grace ends.
    wake: Rc<Notify>,
    reader: JoinHandle<()>,
}

/// What [`State::start`] starts a block's program with.
struct Start<'a> {
    block: BlockId,
    session: rusty_mux_core::SessionId,
    window: WindowId,
    size: Size,
    config: &'a Config,
    started: Started,
    /// Launched with an owner (`Launch.own`): on Windows its program gets
    /// no Job Object, so the mux never ends what it started (pack D182).
    owned: bool,
    /// The program's whole environment, instead of the server's and the
    /// block's `RUSTY_MUX_*` (C75). Never saved (D74).
    env: Option<&'a [(String, String)]>,
    /// Descriptors the program gets at 3, 4, and on (C75).
    fds: Vec<Fd>,
}

/// A started program whose block has no screen or reader yet.
struct Unscreened {
    block: BlockId,
    pty: Rc<Pty>,
    process: Process,
    foreground: Option<process::Foreground>,
    echo: Echo,
    started: Started,
}

impl Unscreened {
    /// The block, reading its PTY into `grid` from now on.
    fn screened(self, shared: &Shared, grid: Grid, parser: AnsiParser) -> BlockRt {
        let mut rt = BlockRt::read_only(grid, parser, self.started.clone());
        self.revive(shared, &mut rt);
        rt
    }

    /// Gives `rt`, a block with no program, this one: its reader starts and
    /// the screen it has stays (C45, D338).
    fn revive(self, shared: &Shared, rt: &mut BlockRt) {
        let wake = Rc::new(Notify::new());
        let reader = rusty_tokio::task::spawn_local(pump(
            shared.clone(),
            self.block,
            self.pty.clone(),
            wake.clone(),
        ));
        rt.live = Some(Live {
            pty: self.pty,
            revoke: Rc::default(),
            process: self.process,
            wake,
            reader,
        });
        rt.foreground = self.foreground;
        rt.echo = self.echo;
        rt.started = self.started;
        rt.unsaved = true;
        rt.finished = false;
        rt.exit = None;
        rt.reaping = false;
    }
}

impl BlockRt {
    /// A block with no program, showing `grid`.
    fn read_only(mut grid: Grid, parser: AnsiParser, started: Started) -> Self {
        grid.collect_program_status = true;
        Self {
            live: None,
            grid,
            parser,
            lazy: Default::default(),
            status: Status::default(),
            seen: terminal::Seen::default(),
            foreground: None,
            echo: Echo::Unknown,
            ports: String::new(),
            waiting: Waiting::default(),
            started,
            unsaved: true,
            spool: None,
            input_seq: 0,
            hold: false,
            custom: false,
            agent: None,
            key: None,
            released: false,
            launched: false,
            finished: false,
            exit: None,
            reaping: false,
            replay: None,
            plugin: None,
            active: Instant::now(),
            parked: None,
            born: 0,
        }
    }

    /// Refuses `method` on an agent's block, until there is a jail-aware
    /// design (Nano, 2026-11-24, "Refuse on agent blocks"). It judges by the
    /// launch facts, not by the optional `AGENT_META`: a launch with an
    /// environment, descriptors or ownership, or the `lel-jail` program,
    /// which is all a restored block still shows (and a block with no
    /// program is refused outright).
    fn refuse_agent(&self, method: &str) -> Result<(), Refusal> {
        // A block with no program is one restored read-only, whose launch
        // facts were not kept (D72), or one that has exited: it cannot be
        // told from an agent's, so it fails closed. A restored shell is
        // started afresh with the default launch, so it is known not to be.
        if self.live.is_none() {
            return Err(format!(
                "{method}: the block has no running program, so it is unknown whether it is an agent's"
            )
            .into());
        }
        let jail = std::path::Path::new(&self.started.program)
            .file_name()
            .is_some_and(|n| n.to_string_lossy().starts_with("lel-jail"));
        if self.custom || self.agent.is_some() || jail {
            return Err(format!("{method}: refused on an agent's block").into());
        }
        Ok(())
    }

    /// The program, or a refusal saying the block is read-only.
    fn live(&self) -> Result<&Live, Refusal> {
        self.live.as_ref().ok_or_else(|| {
            if self.released {
                return "the block is read-only: its pty was released".into();
            }
            if self.hold {
                return "the block is read-only: its program has exited".into();
            }
            "the block is read-only: it was restored after a server restart and its command was not run again"
                .into()
        })
    }

    /// Keeps the history this grid evicts in `spool`, starting with the
    /// lines already waiting (a restore's marker pushes some out). Without a
    /// spool, or once writing fails, the grid stops collecting them: spilling
    /// is on exactly while `self.spool` is some.
    fn keep_history(&mut self, block: BlockId, spool: io::Result<Spool>) {
        let pending = self.grid.take_spilled();
        let kept = spool.and_then(|mut spool| spool.append(pending).map(|()| spool));
        match kept {
            Ok(spool) => {
                self.grid.spill_evicted(true);
                self.spool = Some(spool);
            }
            Err(e) => {
                eprintln!(
                    "rusty-mux-server: block {block}'s history past scrollback will not be kept: {e}"
                );
                self.stop_history();
            }
        }
    }

    /// Appends the lines the grid evicted to the spool. A spool that
    /// fails is dropped with a warning, and its history stops there.
    fn spill(&mut self, block: BlockId) {
        let Some(spool) = self.spool.as_mut() else {
            return self.stop_history();
        };
        let lines = self.grid.take_spilled();
        if lines.is_empty() {
            return;
        }
        if let Err(e) = spool.append(lines) {
            eprintln!("rusty-mux-server: block {block}'s history past scrollback stops here: {e}");
            self.stop_history();
        }
    }

    /// Drops the spool and stops the grid collecting lines for it.
    fn stop_history(&mut self) {
        self.spool = None;
        self.grid.spill_evicted(false);
    }

    fn pid(&self) -> Option<u32> {
        self.live.as_ref().and_then(|l| l.process.pid())
    }

    /// Stops reading (unless the reader is the caller), releases the PTY's
    /// output whatever other handles remain and closes this handle on the
    /// master. The program, for the caller to reap; `None` for a
    /// read-only block.
    fn release(self, abort_reader: bool) -> Option<Process> {
        let live = self.live?;
        if abort_reader {
            live.reader.abort();
        }
        live.pty.release();
        drop(live.pty);
        Some(live.process)
    }
}

pub(crate) struct State {
    /// What the server was started with, under the config file's section.
    base: Config,
    /// `base` with the config file's `server` section over it.
    config: Config,
    /// The listening socket's path, given to each block's program.
    socket: Option<PathBuf>,
    mux: Mux,
    blocks: HashMap<BlockId, BlockRt>,
    /// The server-wide image budget, in bytes ([`IMAGE_CAP`]).
    image_cap: usize,
    /// The next block's [`BlockRt::born`].
    next_born: u64,
    clients: HashMap<ClientId, Outbox>,
    features: HashMap<ClientId, Features>,
    /// Clients sent checkpoints without image pixels (C53 S2b, D463).
    lazy_images: std::collections::HashSet<ClientId>,
    /// Polls since the listening ports were last read, below [`PORTS_EVERY`].
    ports_tick: u8,
    /// The open port forwards (C81).
    forwards: Forwards,
    /// The one clipboard read asked of a block's lease holder per selection
    /// (`true` for primary), until it is answered or [`CLIPBOARD_WAIT`] ends
    /// (C54). A reply that matches none is refused.
    reads: HashMap<(BlockId, bool), (ClientId, Instant)>,
    /// When each client last asked a window to show a session, within
    /// [`SHOW_PERIOD`] (C64).
    shows: HashMap<ClientId, Vec<Instant>>,
    /// The recent API calls (C67).
    calls: crate::calls::CallLog,
    /// The actions each client told the server (C44), in its order.
    actions: HashMap<ClientId, Vec<String>>,
    /// Each `TAKEOVER` client's tokens.
    tokens: HashMap<ClientId, Tokens>,
    /// Clients whose connection ended within [`ORPHAN_GRACE`], each with
    /// that connection's cancel, so only its own expiry drops it.
    orphans: HashMap<ClientId, Rc<Notify>>,
    history: History,
    /// With `--udp`: the associations, offered with `DATAGRAM`.
    datagrams: Option<Registry>,
    /// How long silence and staleness keep a UDP client and its lease.
    lifetimes: Lifetimes,
    /// Orphans whose datagram stream overflowed its budget, each with the
    /// block whose lease was released after [`Lifetimes::lease`], to give
    /// back on takeover.
    stale: HashMap<ClientId, Option<BlockId>>,
    /// Leases silence released, each with its block and the connection
    /// that served the client then, until heard again or taken over.
    silenced: HashMap<ClientId, (BlockId, Rc<Notify>)>,
    /// The consoles a stopping server waits for.
    hosts: pty::Hosts,
    /// Set by [`State::stop`]: no block starts any more.
    stopping: bool,
    /// Plugin blocks whose end the stopping server has audited already.
    plugin_ends: std::collections::HashSet<BlockId>,
    /// What `reload-config` reads the file with.
    pub(crate) loader: crate::settings::Loader,
    /// The keymap in the config file as last read (C43).
    keymap: Option<crate::settings::Keymap>,
    /// A reload is reading the file; one at a time, so a stalled
    /// filesystem holds one thread at most.
    reloading: bool,
    /// What `terminal.list-dir` reads a directory with.
    pub(crate) lister: listing::Lister,
    listings: listing::Gate,
    /// Where sessions are saved across restarts, with `Config::state_dir`.
    store: Option<Store>,
    /// Each block's upload authority (C82), made at its first upload.
    uploads: RefCell<HashMap<BlockId, Arc<upload::Slot>>>,
    /// The event number the store last saved the model at.
    saved_at: Option<u64>,
    /// Numbers each save, newest highest.
    generation: u64,
    /// The server's own account, set by [`State::serve_as`]: unrestricted
    /// on a server other principals share (D164).
    account: Option<Principal>,
    /// The connection told of re-runs with no owner to ask, kept while it
    /// qualifies so a later supervisor does not take over mid-run.
    rerun_supervisor: Option<ClientId>,
    /// The account [`State::share_leases`] made this a shared server for,
    /// applied again to a mux restored from the store.
    shared: Option<Principal>,
    /// Set by [`State::stop_on_request`]: the stop the server's own
    /// account may start with `shutdown`. Taken by the first request.
    shutdown: Option<oneshot::Sender<()>>,
    /// The audit log (C23), in the state directory's `audit/`; `None` with
    /// no state directory, or when [`Controls::audit`] is off (a log that
    /// failed to open is still `Some` and retries).
    audit: Option<crate::audit::Audit>,
    /// Each client's input budget (C23), made at its first write.
    buckets: HashMap<ClientId, crate::controls::Bucket>,
}

/// How long a UDP client outlives silence or an overflow: its lease for
/// `lease`, the client itself for `idle` (`--udp-idle`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Lifetimes {
    pub(crate) idle: Duration,
    pub(crate) lease: Duration,
    /// `--udp-lifetime`: a hard end for every association. While it is set,
    /// a new association is asked for over a socket connection only, never
    /// over UDP, or a client could renew its hour without the front door.
    pub(crate) life: Option<Duration>,
}

/// What became of a client when its connection ended.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Kept {
    /// Dropped, or another connection's now.
    Gone,
    /// Kept for [`ORPHAN_GRACE`], lease and all.
    Orphan,
    /// Its datagram stream overflowed: kept for these lifetimes.
    Stale(Lifetimes),
}

/// Whether a Hello's `lazy_images` is honoured (C53 S2b). Off in a shipped
/// build until part 2 lands: the wire mode is only a checkpoint format so far,
/// and live `Output` still carries pixels.
/// The most bytes of Kitty images all blocks together may hold (C53, D395).
const IMAGE_CAP: usize = 256 << 20;

const LAZY_IMAGES_GRANTED: bool = cfg!(any(test, feature = "lazy-images"));
impl State {
    pub(crate) fn shared(config: Config, socket: Option<PathBuf>) -> Shared {
        if let Some(file) = &config.config_file {
            config.protected.path(file.clone());
        }
        let audit = open_audit(&config);
        let calls = crate::calls::CallLog::new(config.controls.api_history);
        Rc::new(RefCell::new(Self {
            base: config.clone(),
            config,
            socket,
            mux: Mux::new(),
            blocks: HashMap::new(),
            image_cap: IMAGE_CAP,
            next_born: 0,
            clients: HashMap::new(),
            features: HashMap::new(),
            lazy_images: std::collections::HashSet::new(),
            ports_tick: 0,
            forwards: Forwards::default(),
            reads: HashMap::new(),
            shows: HashMap::new(),
            calls,
            actions: HashMap::new(),
            tokens: HashMap::new(),
            orphans: HashMap::new(),
            history: History::new(Uuid::new_v4(), HISTORY),
            datagrams: None,
            lifetimes: Lifetimes {
                idle: ORPHAN_GRACE,
                lease: ORPHAN_GRACE,
                life: None,
            },
            stale: HashMap::new(),
            silenced: HashMap::new(),
            hosts: Default::default(),
            stopping: false,
            plugin_ends: Default::default(),
            loader: crate::settings::reloader(),
            keymap: None,
            reloading: false,
            lister: listing::lister(),
            listings: listing::Gate::default(),
            store: None,
            uploads: RefCell::default(),
            saved_at: None,
            generation: 0,
            account: None,
            rerun_supervisor: None,
            shared: None,
            shutdown: None,
            audit,
            buckets: HashMap::new(),
        }))
    }

    /// Reads the config file at start, before serving: a bad one stops
    /// the server.
    pub(crate) fn load_config(&mut self) -> Result<(), String> {
        self.config = crate::settings::read(&self.base, crate::settings::When::Start)?;
        self.keymap = crate::settings::keymap(&self.base);
        Ok(())
    }

    /// `reload-config`: reads the file off this thread and answers once
    /// read ([`Self::reloaded`]), in a task of its own, so the read lands
    /// even if the connection goes. The connection waits for it before its
    /// next request. A server started with no file refuses, as does a
    /// second reload while one is reading.
    fn reload_config(
        &mut self,
        shared: &Shared,
        client: ClientId,
        req: u64,
    ) -> Result<Outcome, Refusal> {
        if self.base.config_file.is_none() {
            return Err("the server was started with no config file".into());
        }
        if self.reloading {
            return Err("a reload is still reading the config file".into());
        }
        let cancel = self
            .clients
            .get(&client)
            .map(|out| out.cancel().clone())
            .ok_or("no such client")?;
        let read = crate::settings::load_apart(self.loader.clone(), self.base.clone())
            .map_err(|e| format!("reading the config file: {e}"))?;
        self.reloading = true;
        let (done, finished) = oneshot::channel();
        let weak = Rc::downgrade(shared);
        rusty_tokio::task::spawn_local(async move {
            let (result, keymap) = read
                .await
                .unwrap_or_else(|_| (Err("reading the config file failed".into()), None));
            if let Some(shared) = weak.upgrade() {
                shared
                    .borrow_mut()
                    .reloaded(client, &cancel, req, result, keymap);
            }
            // The connection may have gone; nothing waits then.
            let _ = done.send(());
        });
        Ok(Outcome::Later(finished))
    }

    /// `terminal.list-dir` and `terminal.download`: runs `work` on the
    /// blocking pool under [`listing::DEADLINE`], in a task of its own, and
    /// answers once done ([`Self::listed`]). The connection waits for it
    /// before its next request; no other client, PTY or task waits.
    fn run_blocking(
        &mut self,
        shared: &Shared,
        client: ClientId,
        req: u64,
        method: &'static str,
        work: Blocking,
    ) -> Result<oneshot::Receiver<()>, String> {
        let cancel = self
            .clients
            .get(&client)
            .map(|out| out.cancel().clone())
            .ok_or("no such client")?;
        let slot = self.listings.take().map_err(|e| format!("{method}: {e}"))?;
        let work = rusty_tokio::spawn_blocking(move || {
            // Held until the thread ends, not until the deadline.
            let _slot = slot;
            work()
        });
        let (done, finished) = oneshot::channel();
        let weak = Rc::downgrade(shared);
        rusty_tokio::task::spawn_local(async move {
            let answer = match rusty_tokio::time::timeout(listing::DEADLINE, work).await {
                Ok(Ok(listed)) => listed,
                Ok(Err(e)) => Err(format!("the read failed: {e}")),
                Err(_) if method == "terminal.upload" => {
                    Err("the chunk timed out and may still be written, a last one \
                     as the finished file: check what arrived before sending it again"
                        .into())
                }
                Err(_) => Err("the read timed out".into()),
            };
            if let Some(shared) = weak.upgrade() {
                shared
                    .borrow_mut()
                    .listed(client, &cancel, req, method, answer);
            }
            // The connection may have gone; nothing waits then.
            let _ = done.send(());
        });
        Ok(finished)
    }

    /// A listing read `answer`; it goes to the connection that asked,
    /// unless another took its client over, where `req` means nothing.
    fn listed(
        &mut self,
        client: ClientId,
        cancel: &Rc<Notify>,
        req: u64,
        method: &str,
        answer: Result<String, String>,
    ) {
        let message = match answer {
            Ok(text) => Message::Text { req, text },
            Err(reason) => Message::Failed {
                req,
                reason: format!("{method}: {reason}"),
                code: None,
            },
        };
        if self.served_by(client, cancel) {
            self.send(client, &message);
        }
        self.flush();
    }

    /// A reload read `result`: a good config replaces the last and is
    /// announced, a bad one changes nothing. The answer goes to the
    /// connection that asked, unless another took its client over, where
    /// `req` means nothing.
    fn reloaded(
        &mut self,
        client: ClientId,
        cancel: &Rc<Notify>,
        req: u64,
        result: Result<Config, String>,
        keymap: Option<crate::settings::Keymap>,
    ) {
        self.reloading = false;
        let answer = match result {
            Ok(config) => {
                self.config = config;
                // Only a change is announced, and only a keymap that reads;
                // `config-reloaded` comes last, so it ends the news.
                if let Some(new) = keymap.filter(|k| self.keymap != Some(*k)) {
                    self.keymap = Some(new);
                    self.mux.note_keymap_changed(new.hash, new.count);
                }
                self.mux.note_config_reloaded();
                Message::Done { req, created: None }
            }
            Err(reason) => Message::Failed {
                req,
                reason,
                code: None,
            },
        };
        if self.served_by(client, cancel) {
            self.send(client, &answer);
        }
        self.flush();
    }

    /// Whether nothing would notice the server go: no block, no client and
    /// no orphaned client a takeover could still claim (C69 idle exit).
    pub(crate) fn is_idle(&self) -> bool {
        self.blocks.is_empty() && self.clients.is_empty() && self.orphans.is_empty()
    }

    /// Serves as `account`, the server's own: it may disconnect any client
    /// and owns every session no client of another principal created.
    pub(crate) fn serve_as(&mut self, account: Principal) {
        self.account = Some(account);
    }

    /// Makes this a shared server (C26, D232): input leases go by the
    /// principal that created a block's session; see [`Mux::share_leases`].
    pub(crate) fn share_leases(&mut self, account: Principal) {
        self.shared = Some(account.clone());
        self.mux.share_leases(account);
    }

    /// Lets clients of the server's own account ([`State::serve_as`]) stop
    /// it with `shutdown`; the receiver resolves on the first such request.
    pub(crate) fn stop_on_request(&mut self) -> oneshot::Receiver<()> {
        let (stop, requested) = oneshot::channel();
        self.shutdown = Some(stop);
        requested
    }

    /// The server is stopping: starts no more blocks, and ends every
    /// block's program now, as dropping the block would, except that an
    /// owned block's program is only hung up (D87). The consoles to
    /// wait for, which still hold the ones closing when this was called.
    pub(crate) fn stop(&mut self) -> pty::Hosts {
        self.save_now();
        self.stopping = true;
        // Synchronously: the pumps that would record these may not get to run
        // before the server exits.
        let plugins: Vec<(BlockId, String)> = self
            .blocks
            .iter()
            .filter_map(|(b, rt)| rt.plugin.as_ref().map(|p| (*b, p.ty().to_owned())))
            .collect();
        for (block, ty) in plugins {
            self.audit(
                "plugin-end",
                &[("block", &block), ("type", &ty), ("how", &"stopped")],
            );
            self.plugin_ends.insert(block);
        }
        for (block, rt) in self.blocks.drain() {
            let owned = self.mux.block(block).is_some_and(|b| b.owner().is_some());
            match rt.release(true) {
                Some(process) if owned => process.abandon(),
                other => drop(other),
            }
        }
        std::mem::take(&mut self.hosts)
    }

    /// Offers `DATAGRAM` from now on, handing out associations of
    /// `registry`.
    pub(crate) fn offer_datagrams(&mut self, registry: Registry, lifetimes: Lifetimes) {
        self.datagrams = Some(registry);
        self.lifetimes = lifetimes;
    }

    /// The connection owning `cancel`, serving `client`, is a datagram
    /// stream.
    pub(crate) fn over_datagram(&mut self, client: ClientId, cancel: &Rc<Notify>) {
        if let Some(out) = self
            .clients
            .get_mut(&client)
            .filter(|o| o.belongs_to(cancel))
        {
            out.over_datagram();
        }
    }

    /// What this server offers: [`OFFERED`], and `DATAGRAM` with `--udp`.
    fn offered(&self) -> Features {
        let offered = match self.datagrams {
            Some(_) => OFFERED.union(Features::DATAGRAM),
            None => OFFERED,
        };
        match self.config.plugins.is_empty() {
            true => offered,
            false => offered
                .union(Features::BLOCK_PLUGINS)
                .union(Features::PLUGIN_EVENTS),
        }
    }

    #[cfg(all(test, unix))]
    pub(crate) fn test_cwd(&self) -> &std::ffi::OsStr {
        &self.config.cwd
    }

    #[cfg(test)]
    pub(crate) fn lease_of(&self, block: BlockId) -> Option<ClientId> {
        self.mux.block(block)?.lease()
    }

    #[cfg(all(test, unix))]
    pub(crate) fn test_lifetimes(&mut self, lifetimes: Lifetimes) {
        self.lifetimes = lifetimes;
    }

    /// Makes `client` stale, as its datagram stream overflowing its budget
    /// would, without the output it takes to get there.
    #[cfg(all(test, unix))]
    pub(crate) fn test_go_stale(&mut self, client: ClientId) {
        self.go_stale(client);
    }

    #[cfg(all(test, unix))]
    pub(crate) fn is_stale(&self, client: ClientId) -> bool {
        self.stale.contains_key(&client)
    }

    #[cfg(test)]
    pub(crate) fn has_client(&self, client: ClientId) -> bool {
        self.clients.contains_key(&client)
    }

    /// Whether `client` is still served by the connection owning `cancel`,
    /// and not dropped or taken over.
    /// Whether the connection owning `cancel` still serves `client`, or
    /// left it a stale orphan: silence on its path still counts for it.
    pub(crate) fn kept_by(&self, client: ClientId, cancel: &Rc<Notify>) -> bool {
        let stale = self.stale.contains_key(&client) && self.orphaned_by(client, cancel);
        stale || self.served_by(client, cancel)
    }

    pub(crate) fn served_by(&self, client: ClientId, cancel: &Rc<Notify>) -> bool {
        self.clients
            .get(&client)
            .is_some_and(|out| out.belongs_to(cancel))
    }

    /// Registers a client of `principal`, whom the server verified, and
    /// negotiates features and, with `EVENT_SEQ`, replays the events after
    /// `resume` when they are all still held. With `TAKEOVER` and a valid
    /// `takeover` by the same principal, the connection continues that
    /// client instead: its id, name, attachment and lease stay, and
    /// replacing its outbox closes the old connection. Either way the
    /// client is now reached by `transport`.
    // Tests use it; the Windows test build has none that do.
    #[cfg(test)]
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub(crate) fn connect(
        &mut self,
        outbox: Outbox,
        principal: Principal,
        transport: Transport,
        theirs: Features,
        resume: Option<Cursor>,
        takeover: Option<Takeover>,
    ) -> ClientId {
        self.connect_with(
            outbox, principal, transport, theirs, resume, takeover, false,
        )
    }

    /// [`Self::connect`] for a client that may also ask for pixel-free image
    /// checkpoints (`lazy_images`, C53 S2b): granted only with
    /// [`Features::IMAGES`] and the server's `lazy-images` feature, and the
    /// Welcome says so. Part 1 only: no shipped
    /// client asks yet, because live `Output` still carries pixels and
    /// placements against stubs wait on part 2.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn connect_with(
        &mut self,
        outbox: Outbox,
        principal: Principal,
        transport: Transport,
        theirs: Features,
        resume: Option<Cursor>,
        takeover: Option<Takeover>,
        lazy_images: bool,
    ) -> ClientId {
        let features = theirs.intersection(self.offered());
        let lazy_images = lazy_images && LAZY_IMAGES_GRANTED && features.contains(Features::IMAGES);
        let who = principal.clone();
        // A takeover must not get a screen its time has run out on (C14).
        self.mux.expire_grants(now_ms());
        let continued = takeover.and_then(|t| self.takes_over(t, &principal, features));
        let client = match continued {
            Some(client) => {
                let moved = self.mux.reconnect(client, transport);
                in_step("reconnect", moved);
                client
            }
            None => self.mux.connect(principal, transport),
        };
        // The new connection numbers its requests afresh.
        self.forget_keys(client);
        // Waiting out an orphan's grace ends at its takeover.
        if let Some(ended) = self.orphans.remove(&client) {
            ended.notify_one();
        }
        self.silenced.remove(&client);
        let released = self.stale.remove(&client).flatten();
        self.clients.insert(client, outbox);
        self.features.insert(client, features);
        if lazy_images {
            self.lazy_images.insert(client);
        } else {
            self.lazy_images.remove(&client);
        }
        let token = features.contains(Features::TAKEOVER).then(Uuid::new_v4);
        // Presenting a valid token proves the client holds it, so it stays
        // good until the new one is proven; the token before it retires.
        let confirmed = continued.and(takeover).map(|t| t.token);
        match token {
            Some(current) => self.tokens.insert(client, Tokens { current, confirmed }),
            None => self.tokens.remove(&client),
        };
        let (cursor, missed) = if features.contains(Features::EVENT_SEQ) {
            let (cursor, missed) = self.missed(resume, features, &who);
            (Some(cursor), missed)
        } else {
            (None, Vec::new())
        };
        self.send(
            client,
            &Message::Welcome {
                lazy_images,
                features,
                client,
                cursor,
                token,
                version: Some(rusty_mux_proto::VERSION.into()),
            },
        );
        missed.iter().for_each(|m| self.send(client, m));
        // A stale client's lease, released while it was away, comes back
        // on the connection that took it over.
        if let Some(block) = released {
            self.regain_lease(client, block);
        }
        // A taken-over client may still be attached; its new connection has
        // no screen yet, so it gets one before any live output.
        // It also learns who echoes there, as on an attach.
        if let Some(block) = continued.and_then(|c| self.mux.client(c)?.attached()) {
            self.send_snapshot(client, block);
            if !self.check_echo(block) {
                self.send_echo(client, block);
            }
        }
        self.flush();
        client
    }

    /// Whether `event` moves focus onto a floating block (C42) for a
    /// client without [`Features::FLOATS`]: it knows only tiles, so it is
    /// never told, and keeps the focus it has.
    fn focus_unseen(&self, features: Features, event: &Event) -> bool {
        let Event::FocusChanged {
            window,
            block: Some(block),
        } = event
        else {
            return false;
        };
        !features.contains(Features::FLOATS) && self.floats_on(*window, *block)
    }

    fn floats_on(&self, window: WindowId, block: BlockId) -> bool {
        self.mux
            .window(window)
            .is_some_and(|w| w.floats().iter().any(|f| f.block == block))
    }

    /// Where a client's stream starts, and the events it missed: from
    /// `resume` when possible, else from now with nothing to replay. Only
    /// events its `features` let it receive are replayed.
    fn missed(
        &self,
        resume: Option<Cursor>,
        features: Features,
        principal: &Principal,
    ) -> (Cursor, Vec<Message>) {
        let replay = resume.and_then(|from| Some((from, self.history.since(from)?)));
        let Some((from, events)) = replay else {
            return (self.history.cursor(), Vec::new());
        };
        let messages = events
            .filter(|(_, event)| receives(features, principal, event))
            .filter(|(_, event)| !self.focus_unseen(features, event))
            .map(|(seq, event)| Message::Event {
                seq: Some(*seq),
                event: event.clone(),
            })
            .collect();
        (from, messages)
    }

    /// The client `takeover` names, if it is connected or kept for a
    /// reconnect, the token is its current or confirmed one, the new
    /// connection is `principal`'s, as the client is, and it negotiated
    /// exactly the client's features.
    /// Only `TAKEOVER` clients hold a token. Equal features keep what the
    /// client is already attached to and subscribed for (a checkpoint
    /// version, event numbering) valid on the new connection. A token
    /// leaked to another principal continues nothing: that connection
    /// becomes a client of its own, and the token stays good.
    fn takes_over(
        &self,
        takeover: Takeover,
        principal: &Principal,
        features: Features,
    ) -> Option<ClientId> {
        let tokens = self.tokens.get(&takeover.client)?;
        let matches = |token: &Uuid| {
            rusty_crypto_key::constant_time_eq(token.as_bytes(), takeover.token.as_bytes())
        };
        let valid = matches(&tokens.current) | tokens.confirmed.as_ref().is_some_and(matches);
        let same = self.features.get(&takeover.client) == Some(&features);
        let known = self.clients.contains_key(&takeover.client)
            || self.orphans.contains_key(&takeover.client);
        let theirs = self
            .mux
            .client(takeover.client)
            .is_some_and(|c| c.principal().id() == principal.id());
        (valid && same && known && theirs).then_some(takeover.client)
    }

    /// Forgets a client whose connection, the one owning `cancel`, ended. A
    /// client the server already dropped for exceeding its budget is gone
    /// from every map; one another connection took over is not this
    /// connection's to forget. A client that can be taken over is kept
    /// instead, for [`ORPHAN_GRACE`], with its attachment and lease;
    /// whether it was, so the caller calls [`Self::expire`] after the
    /// grace. A client that means to leave detaches first.
    pub(crate) fn disconnect(&mut self, client: ClientId, cancel: &Rc<Notify>) -> Kept {
        if self.stale.contains_key(&client) && self.orphaned_by(client, cancel) {
            return Kept::Stale(self.lifetimes);
        }
        if !self.served_by(client, cancel) {
            return Kept::Gone;
        }
        if self.tokens.contains_key(&client) {
            self.clients.remove(&client);
            self.orphans.insert(client, cancel.clone());
            return Kept::Orphan;
        }
        self.drop_client(client);
        self.flush();
        Kept::Gone
    }

    /// Whether `client` is an orphan of the connection owning `cancel`.
    pub(crate) fn orphaned_by(&self, client: ClientId, cancel: &Rc<Notify>) -> bool {
        self.orphans
            .get(&client)
            .is_some_and(|ended| Rc::ptr_eq(ended, cancel))
    }

    /// A datagram client over its budget: ends its connection but keeps the
    /// client as a stale orphan, as lifetime B keeps a silent one. Its
    /// takeover sends the screen again, so nothing discarded is missed.
    fn go_stale(&mut self, client: ClientId) {
        let Some(out) = self.clients.remove(&client) else {
            return;
        };
        eprintln!("rusty-mux-server: client {client}: UDP output over budget, kept for a takeover");
        let cancel = out.cancel().clone();
        // A lease silence released on this connection comes back on the
        // takeover, as a stale one does.
        let released = self.silenced.get(&client);
        let held = released
            .filter(|(_, by)| Rc::ptr_eq(by, &cancel))
            .map(|(b, _)| *b);
        self.orphans.insert(client, cancel);
        self.stale.insert(client, held);
    }

    /// A stale orphan's lease time is up: releases its lease, kept for its
    /// takeover.
    pub(crate) fn release_stale(&mut self, client: ClientId, cancel: &Rc<Notify>) {
        if !self.orphaned_by(client, cancel) {
            return;
        }
        let Some(held) = self.stale.get_mut(&client) else {
            return;
        };
        let block = self.mux.client(client).and_then(|c| c.attached());
        let Some(block) =
            block.filter(|&b| self.mux.block(b).and_then(|b| b.lease()) == Some(client))
        else {
            return;
        };
        *held = Some(block);
        if let Err(err) = self.mux.release_lease(client, block) {
            eprintln!("rusty-mux-server: model out of step on a stale lease: {err}");
        }
        self.flush();
    }

    /// Releases the lease each of `clients` holds on its attached block:
    /// the path they are on went silent. Returns what was released, for
    /// [`Self::regain`].
    pub(crate) fn release_silent(&mut self, clients: &[(ClientId, Rc<Notify>)]) -> Vec<Released> {
        let held = |(client, cancel): &(ClientId, Rc<Notify>)| {
            let block = self.mux.client(*client)?.attached()?;
            let leased = self.mux.block(block)?.lease() == Some(*client);
            leased.then(|| (*client, block, cancel.clone()))
        };
        let released: Vec<_> = clients.iter().filter_map(held).collect();
        for (client, block, cancel) in &released {
            if let Err(err) = self.mux.release_lease(*client, *block) {
                eprintln!("rusty-mux-server: model out of step on a silent lease: {err}");
            }
            self.silenced.insert(*client, (*block, cancel.clone()));
            // Stale already: its takeover gets the lease back.
            if let Some(held) = self.stale.get_mut(client) {
                *held = Some(*block);
            }
        }
        self.flush();
        released
    }

    /// Gives each client the lease silence released, where the same
    /// connection still serves it, it is still attached there and the
    /// lease is still free. A client that went stale on that connection
    /// since got the lease recorded for its takeover; one taken over
    /// meanwhile is its new connection's to lease.
    pub(crate) fn regain(&mut self, released: &[Released]) {
        for (client, block, cancel) in released {
            let ours = self
                .silenced
                .get(client)
                .is_some_and(|(_, by)| Rc::ptr_eq(by, cancel));
            if ours {
                self.silenced.remove(client);
            }
            if self.served_by(*client, cancel) {
                self.regain_lease(*client, *block);
            }
        }
        self.flush();
    }

    /// Tells clients with `IDENTITY` that each of `clients` the same
    /// connection still serves is reached at a new address: its UDP
    /// association roamed. A client taken over elsewhere is not this
    /// association's any more.
    pub(crate) fn roamed(&mut self, clients: &[(ClientId, Rc<Notify>)]) {
        for (client, cancel) in clients {
            if self.served_by(*client, cancel) {
                let moved = self.mux.reconnect(*client, Transport::Datagram);
                in_step("roam", moved);
            }
        }
        self.flush();
    }

    /// Gives `client` the lease on `block` if it is still attached there
    /// and the lease is still free.
    fn regain_lease(&mut self, client: ClientId, block: BlockId) {
        let free = self.mux.block(block).is_some_and(|b| b.lease().is_none());
        let attached = self.mux.client(client).and_then(|c| c.attached()) == Some(block);
        if free && attached && self.mux.acquire_lease(client, block).is_err() {
            eprintln!("rusty-mux-server: model out of step regaining a lease");
        }
    }

    /// The grace of the connection owning `cancel` ended: drops `client`
    /// unless another connection took it over meanwhile.
    pub(crate) fn expire(&mut self, client: ClientId, cancel: &Rc<Notify>) {
        if !self.orphaned_by(client, cancel) {
            return;
        }
        self.drop_client(client);
        self.flush();
    }

    fn drop_client(&mut self, client: ClientId) {
        let orphan = self.orphans.remove(&client).is_some();
        self.stale.remove(&client);
        self.silenced.remove(&client);
        if self.clients.remove(&client).is_none() && !orphan {
            return;
        }
        self.features.remove(&client);
        self.lazy_images.remove(&client);
        self.forwards.close_client(client);
        self.tokens.remove(&client);
        self.shows.remove(&client);
        self.actions.remove(&client);
        self.buckets.remove(&client);
        self.forget_keys(client);
        if let Err(err) = self.mux.disconnect(client) {
            eprintln!("rusty-mux-server: model out of step on disconnect: {err}");
        }
    }

    /// Keeps `kind`'s call in the history ring (C67): its name, caller,
    /// result and time, nothing of its body.
    fn note_call(
        &mut self,
        client: ClientId,
        kind: String,
        began: Instant,
        outcome: &Result<Outcome, Refusal>,
    ) {
        if crate::calls::is_noise(&kind) {
            return;
        }
        let who = self
            .mux
            .client(client)
            .map_or_else(String::new, |c| c.principal().id().to_string());
        let result = match outcome {
            Ok(_) => "ok",
            Err(Refusal { code: None, .. }) => "refused",
            Err(Refusal {
                code: Some(code), ..
            }) => match code {
                Code::NotFound => "not_found",
                Code::MethodNotFound => "method_not_found",
                Code::LimitReached => "limit_reached",
            },
        };
        self.calls.push(crate::calls::Call {
            at_ms: now_ms(),
            who,
            method: kind,
            result,
            micros: u64::try_from(began.elapsed().as_micros()).unwrap_or(u64::MAX),
        });
    }

    /// Applies one request. Returns input for the caller to write to a PTY
    /// after releasing the borrow.
    #[cfg(all(test, unix))]
    pub(crate) fn request(shared: &Shared, client: ClientId, message: Message) -> Option<Pending> {
        Self::request_with(shared, client, message, Passed::None)
    }

    /// [`Self::request`] for a frame that came with `passed` (C75): only a
    /// launch takes descriptors, and any it does not take are closed.
    pub(crate) fn request_with(
        shared: &Shared,
        client: ClientId,
        message: Message,
        passed: Passed,
    ) -> Option<Pending> {
        let mut this = shared.borrow_mut();
        // A request proves the client got this connection's Welcome, and
        // with it the current token.
        if let Some(tokens) = this.tokens.get_mut(&client) {
            tokens.confirmed = Some(tokens.current);
        }
        // Grants end on time before anything relies on them (C77).
        this.mux.expire_grants(now_ms());
        if matches!(
            message,
            Message::ForwardData { .. } | Message::ForwardAck { .. } | Message::CloseForward { .. }
        ) {
            this.forward_frame(client, message);
            this.flush();
            return None;
        }
        let kind = crate::calls::kind_of(&message);
        let began = Instant::now();
        let (req, outcome) = this.apply(shared, client, message, passed);
        this.note_call(client, kind, began, &outcome);
        let write = match outcome {
            Ok(Outcome::Done(created)) => {
                this.send(client, &Message::Done { req, created });
                None
            }
            Ok(Outcome::Attached(block)) => {
                this.send(client, &Message::Done { req, created: None });
                this.send_snapshot(client, block);
                if !this.check_echo(block) {
                    this.send_echo(client, block);
                }
                None
            }
            Ok(Outcome::Reply(frames)) => {
                frames.into_iter().for_each(|f| this.send_frame(client, f));
                None
            }
            Ok(Outcome::Write(write)) => Some(Pending::Write(write)),
            Ok(Outcome::Later(done)) => Some(Pending::Reload(done)),
            Ok(Outcome::Blocking { method, work }) => {
                match this.run_blocking(shared, client, req, method, work) {
                    Ok(done) => Some(Pending::Reload(done)),
                    Err(reason) => {
                        this.send(
                            client,
                            &Message::Failed {
                                req,
                                reason,
                                code: None,
                            },
                        );
                        None
                    }
                }
            }
            Err(Refusal { reason, code }) => {
                this.send(client, &Message::Failed { req, reason, code });
                None
            }
        };
        this.flush();
        write
    }

    fn apply(
        &mut self,
        shared: &Shared,
        client: ClientId,
        message: Message,
        passed: Passed,
    ) -> (u64, Result<Outcome, Refusal>) {
        use Message as M;
        let launches = matches!(message, M::CreateBlock { .. } | M::Split { .. });
        if !launches && !matches!(passed, Passed::None) {
            eprintln!("rusty-mux-server: client {client}: closing descriptors a request passed");
        }
        let done = |r: Result<(), rusty_mux_core::Error>| {
            r.map(|()| Outcome::Done(None)).map_err(Refusal::from)
        };
        match message {
            M::CreateSession { req, name } => {
                if let Err(refusal) = self.check_session_limit(client) {
                    return (req, Err(refusal));
                }
                let result = match name.is_empty() && self.has(client, Features::SESSION_NAMES) {
                    true => self.mux.create_generated_session(name_seed()),
                    false => self.mux.create_session(name),
                }
                .and_then(|session| self.record_creator(session, client).map(|()| session));
                (
                    req,
                    result
                        .map(|s| Outcome::Done(Some(s.uuid())))
                        .map_err(Refusal::from),
                )
            }
            M::CreateWindow { req, session, name } => {
                let result = self.mux.create_window(session, name);
                (
                    req,
                    result
                        .map(|w| Outcome::Done(Some(w.uuid())))
                        .map_err(Refusal::from),
                )
            }
            M::CreateBlock {
                req,
                window,
                size,
                launch,
            } => {
                // As the catalog's contract: a launch only on a connection
                // that negotiated it.
                let fds = match self.check_launch(client, &launch, passed) {
                    Ok(fds) => fds,
                    Err(refusal) => return (req, Err(refusal)),
                };
                (
                    req,
                    self.create_block(shared, client, window, size, &launch, fds, None),
                )
            }
            M::Split {
                req,
                block,
                side,
                launch,
            } => (
                req,
                self.require(client, Features::LAYOUT, "split")
                    .and_then(|()| self.check_launch(client, &launch, passed))
                    .and_then(|fds| self.owns(client, [block]).map(|()| fds))
                    .and_then(|fds| self.split(shared, client, block, side, &launch, fds)),
            ),
            M::Zoom { req, block } => (
                req,
                self.require(client, Features::LAYOUT, "zoom")
                    .and_then(|()| done(self.mux.zoom(block))),
            ),
            M::Unzoom { req, window } => (
                req,
                self.require(client, Features::LAYOUT, "unzoom")
                    .and_then(|()| done(self.mux.unzoom(window))),
            ),
            M::SelectWindow { req, window } => (
                req,
                self.require(client, Features::ACTIVE_WINDOW, "select-window")
                    .and_then(|()| done(self.mux.select_window(window))),
            ),
            M::CloseWindow { req, window } => (
                req,
                self.require(client, Features::CLOSE_WINDOW, "close-window")
                    .and_then(|()| {
                        self.mux
                            .authorize_close_window(client, window)
                            .map_err(Refusal::from)
                    })
                    .and_then(|()| done(self.mux.close_window(window))),
            ),
            M::ResizeSplit {
                req,
                block,
                axis,
                share,
            } => (
                req,
                self.owns(client, [block]).and_then(|()| {
                    self.edit(client, "resize-split", |mux| {
                        mux.resize_split(block, axis, share)
                    })
                }),
            ),
            M::SwapBlocks { req, block, other } => (
                req,
                self.owns(client, [block, other]).and_then(|()| {
                    self.edit(client, "swap-blocks", |mux| mux.swap_blocks(block, other))
                }),
            ),
            M::MoveBlock {
                req,
                block,
                beside,
                side,
            } => (
                req,
                self.owns(client, [Some(block), beside].into_iter().flatten())
                    .and_then(|()| {
                        self.edit(client, "move-block", |mux| {
                            mux.move_block(block, beside, side)
                        })
                    }),
            ),
            M::DetachBlock { req, block } => (
                req,
                self.owns(client, [block]).and_then(|()| {
                    self.edit(client, "detach-block", |mux| mux.detach_block(block))
                }),
            ),
            M::PlaceFloat { req, block, at } => (
                req,
                self.owns(client, [block]).and_then(|()| {
                    self.edit_needing(FLOATS_EDIT, client, "place-float", |mux| {
                        mux.place_float(block, at)
                    })
                }),
            ),
            M::StackFloat { req, block, top } => (
                req,
                self.owns(client, [block]).and_then(|()| {
                    self.edit_needing(FLOATS_EDIT, client, "stack-float", |mux| {
                        mux.stack_float(block, top)
                    })
                }),
            ),
            M::MoveWindow { req, window, index } => (
                req,
                self.edit(client, "move-window", |mux| mux.move_window(window, index)),
            ),
            M::FocusBlock { req, block } => (
                req,
                self.require(client, Features::FOCUS, "focus-block")
                    .and_then(|()| done(self.mux.focus_block(block))),
            ),
            M::MoveFocus {
                req,
                window,
                toward,
            } => (
                req,
                self.require(client, Features::FOCUS, "move-focus")
                    .and_then(|()| done(self.mux.move_focus(window, toward))),
            ),
            M::ArchiveBlock {
                req,
                block,
                card,
                label,
                why,
            } => (
                req,
                self.require(client, Features::ARCHIVE, "archive-block")
                    .and_then(|()| self.archive_block(client, block, card, label, why)),
            ),
            M::ArchiveList { req, card, before } => (
                req,
                self.require(client, Features::ARCHIVE, "archive-list")
                    .and_then(|()| self.archive_list(client, req, card, before)),
            ),
            M::ArchiveShow { req, id } => (
                req,
                self.require(client, Features::ARCHIVE, "archive-show")
                    .and_then(|()| self.archive_show(client, req, id)),
            ),
            M::ArchiveReplay {
                req,
                window,
                size,
                id,
            } => (
                req,
                self.require(client, Features::ARCHIVE_REPLAY, "archive-replay")
                    .and_then(|()| self.archive_replay(client, window, size, &id)),
            ),
            M::ArchiveLabel { req, id, rating } => (
                req,
                self.require(client, Features::ARCHIVE_LABEL, "archive-label")
                    .and_then(|()| self.archive_label(client, &id, rating.as_deref())),
            ),
            M::ReloadConfig { req } => (
                req,
                self.require(client, Features::CONFIG_RELOAD, "reload-config")
                    .and_then(|()| self.reload_config(shared, client, req)),
            ),
            M::Attach { req, block } => {
                if let Err(refusal) = self.require(client, Features::CHECKPOINT_V6, "attach") {
                    return (req, Err(refusal));
                }
                if self.clients.get(&client).is_some_and(|out| out.attaching()) {
                    return (req, Err("checkpoint transfer already in progress".into()));
                }
                // Its output ended and its program is being reaped: nothing
                // is left to send a checkpoint from.
                if self.mux.block(block).is_some() && !self.blocks.contains_key(&block) {
                    return (req, Err(format!("block {block} is closing").into()));
                }
                let result = self.mux.attach(client, block);
                (
                    req,
                    result
                        .map(|()| Outcome::Attached(block))
                        .map_err(Refusal::from),
                )
            }
            M::Detach { req } => {
                if let Some(out) = self.clients.get(&client) {
                    out.end_history();
                }
                (req, done(self.mux.detach(client)))
            }
            M::AcquireLease { req, block } => (req, done(self.mux.acquire_lease(client, block))),
            M::ReleaseLease { req, block } => (req, done(self.mux.release_lease(client, block))),
            M::Input { req, block, data } => (req, self.input(client, req, block, data)),
            M::Resize { req, block, size } => (req, self.resize(client, block, size)),
            M::CloseBlock { req, block } => (
                req,
                done(
                    self.mux
                        .authorize_close(client, block)
                        .and_then(|()| self.mux.close_block(block)),
                ),
            ),
            M::Sync { req } => (req, Ok(Outcome::Done(None))),
            // It starts a program, which a call has no runtime for: here.
            M::BlockCall {
                req,
                block,
                method,
                args,
            } if method == "terminal.rerun" => (
                req,
                self.require(client, Features::BLOCK_CALL.union(Features::HOLD), &method)
                    .and_then(|()| self.rerun(shared, client, block, &args)),
            ),
            M::BlockCall {
                req,
                block,
                method,
                args,
            } => (
                req,
                self.require(client, Features::BLOCK_CALL, "a block call")
                    .and_then(|()| self.block_call(client, req, block, &method, args)),
            ),
            M::List { req } => (
                req,
                self.require(client, Features::INSPECT, "list")
                    .and_then(|()| self.list(client, req)),
            ),
            M::Whoami { req } => (
                req,
                self.require(client, Features::IDENTITY, "whoami")
                    .and_then(|()| self.whoami(client, req)),
            ),
            M::ApiHistory { req } => (
                req,
                self.require(client, Features::API_HISTORY, "api-history")
                    .and_then(|()| self.api_history(client, req)),
            ),
            M::BlockTypes { req } => (
                req,
                self.require(client, Features::BLOCK_PLUGINS, "block-types")
                    .and_then(|()| self.block_types()),
            ),
            M::Rename { req, target, name } => (
                req,
                self.require(client, Features::LABELS, "rename")
                    .and_then(|()| {
                        self.mux
                            .authorize_manage(client, target)
                            .map_err(Refusal::from)
                    })
                    .and_then(|()| match target {
                        EntityId::Block(block) => self.owns(client, [block]),
                        _ => Ok(()),
                    })
                    .and_then(|()| done(self.mux.rename(target, name))),
            ),
            M::NameSession { req, session, name } => (
                req,
                self.require(client, Features::NAME_SESSION, "name-session")
                    .and_then(|()| {
                        self.mux
                            .authorize_manage(client, EntityId::Session(session))
                            .map_err(Refusal::from)
                    })
                    .and_then(|()| done(self.mux.name_session(session, name))),
            ),
            M::Disconnect {
                req,
                client: target,
            } => (
                req,
                self.require(client, Features::LABELS, "disconnect")
                    .and_then(|()| self.disconnect_other(client, target)),
            ),
            M::GrantLease {
                req,
                block,
                client: grantee,
                until,
            } => (
                req,
                self.require(client, Features::INPUT_GATE, "grant-lease")
                    .and_then(|()| done(self.mux.grant(client, block, grantee, until, now_ms()))),
            ),
            M::ShareSession {
                req,
                session,
                client: guest,
                until,
            } => (
                req,
                self.require(client, Features::SHARING, "share-session")
                    .and_then(|()| done(self.mux.share(client, session, guest, until, now_ms()))),
            ),
            M::UnshareSession {
                req,
                session,
                client: guest,
            } => (
                req,
                self.require(client, Features::SHARING, "unshare-session")
                    .and_then(|()| done(self.mux.unshare(client, session, guest))),
            ),
            M::RevokeLease {
                req,
                block,
                client: grantee,
            } => (
                req,
                self.require(client, Features::INPUT_GATE, "revoke-lease")
                    .and_then(|()| done(self.mux.revoke(client, block, grantee))),
            ),
            M::RequestLease { req, block } => (
                req,
                self.require(client, Features::LEASE_REQUESTS, "request-lease")
                    .and_then(|()| self.request_lease(client, block)),
            ),
            M::Shutdown { req } => (
                req,
                self.require(client, Features::SHUTDOWN, "shutdown")
                    .and_then(|()| self.shutdown(client)),
            ),
            #[cfg(target_os = "linux")]
            M::SignalBlock { req, block, signal } => (
                req,
                self.require(client, Features::SIGNAL_RELEASE, "signal-block")
                    .and_then(|()| self.signal_block(client, block, signal)),
            ),
            #[cfg(target_os = "linux")]
            M::ReleaseBlock { req, block } => (
                req,
                self.require(client, Features::SIGNAL_RELEASE, "release-block")
                    .and_then(|()| self.release_block(shared, client, block)),
            ),
            #[cfg(not(target_os = "linux"))]
            M::SignalBlock { req, .. } | M::ReleaseBlock { req, .. } => (
                req,
                Err("signal and release are supported on Linux only".into()),
            ),
            M::ClipboardReply {
                req,
                block,
                selection,
                data,
            } => (
                req,
                self.require(client, Features::CLIPBOARD, "a clipboard reply")
                    .and_then(|()| self.clipboard_reply(client, req, block, selection, data)),
            ),
            M::OpenForward {
                req,
                block,
                port,
                id,
            } => (
                req,
                self.require(client, Features::PORT_FORWARD, "a port forward")
                    .and_then(|()| self.open_forward(shared, client, block, port, id)),
            ),
            M::ShowSession { req, session, to } => (
                req,
                self.require(client, Features::SHOW_SESSION, "show-session")
                    .and_then(|()| self.show_session(client, session, to)),
            ),
            M::SetActions { req, actions } => (
                req,
                self.require(client, Features::CLIENT_ACTIONS, "set-actions")
                    .and_then(|()| self.set_actions(client, actions)),
            ),
            M::ListActions {
                req,
                client: target,
            } => (
                req,
                self.require(client, Features::CLIENT_ACTIONS, "client-actions")
                    .and_then(|()| self.list_actions(client, req, target)),
            ),
            M::RunAction {
                req,
                client: target,
                action,
            } => (
                req,
                self.require(client, Features::CLIENT_ACTIONS, "run-client-action")
                    .and_then(|()| self.run_action(client, target, action)),
            ),
            M::OpenDatagram { req } => (
                req,
                self.require(client, Features::DATAGRAM, "a datagram association")
                    .and_then(|()| self.open_datagram(client, req)),
            ),
            other => (0, Err(format!("not a client request: {other:?}").into())),
        }
    }

    /// Opens forward `id` to `127.0.0.1:port` for the holder of `block`'s
    /// input lease (C81). Done once it is accepted; the dial follows, and
    /// its failure closes the forward.
    fn open_forward(
        &mut self,
        shared: &Shared,
        client: ClientId,
        block: BlockId,
        port: u16,
        id: u64,
    ) -> Result<Outcome, Refusal> {
        self.mux
            .authorize_input(client, block)
            .map_err(Refusal::from)?;
        if port == 0 {
            return Err("port 0 is no port".into());
        }
        let ends = self.forwards.open(client, id, block)?;
        rusty_tokio::task::spawn_local(forward::run(Rc::downgrade(shared), port, ends));
        Ok(Outcome::Done(None))
    }

    /// A forward's data, credit or close from `client`, none of which is
    /// answered: a violation closes the forward instead.
    fn forward_frame(&mut self, client: ClientId, message: Message) {
        if !self.has(client, Features::PORT_FORWARD) {
            return;
        }
        let (id, broken) = match message {
            Message::ForwardData { id, data } => (id, self.forwards.data(client, id, data)),
            Message::ForwardAck { id, n } => (id, self.forwards.ack(client, id, n)),
            Message::CloseForward { id, .. } => {
                self.forwards.close(client, id);
                return;
            }
            _ => return,
        };
        if let Err(why) = broken {
            self.end_forward(client, id, Some(why));
        }
    }

    /// Closes forward `id` and tells its client, if it was still open.
    fn end_forward(&mut self, client: ClientId, id: u64, reason: Option<String>) {
        if self.forwards.close(client, id) {
            self.send(client, &Message::CloseForward { id, reason });
        }
    }

    /// The task of forward `tag` is done, because the target closed, failed,
    /// or never answered. A forward that is no longer this instance has
    /// nothing to say.
    pub(crate) fn forward_ended(&mut self, tag: forward::Tag, reason: Option<String>) {
        if self.forwards.close_tag(tag) {
            let id = tag.id;
            self.send(tag.client, &Message::CloseForward { id, reason });
        }
    }

    /// The target got a chunk of `n` bytes of the client's data: the client
    /// may send that many more.
    pub(crate) fn forward_wrote(&mut self, tag: forward::Tag, n: usize) {
        if self.forwards.wrote(tag, n) {
            let n = u32::try_from(n).unwrap_or(u32::MAX);
            self.send(tag.client, &Message::ForwardAck { id: tag.id, n });
        }
    }

    /// How many bytes the target's side may send to the client now.
    pub(crate) fn forward_credit(&mut self, tag: forward::Tag) -> usize {
        self.forwards.credit(tag)
    }

    /// Sends the client what the target wrote.
    pub(crate) fn forward_sent(&mut self, tag: forward::Tag, data: Vec<u8>) {
        if self.forwards.sent(tag, data.len()) {
            self.send(tag.client, &Message::ForwardData { id: tag.id, data });
        }
    }

    /// Closes the forwards whose client went, left the block, or lost an
    /// owner-only block's lease, and those of a block that closed.
    fn check_forwards(&mut self) {
        let (mux, clients) = (&self.mux, &self.clients);
        let ended = self.forwards.retain(|client, block| {
            let attached = mux.client(client).and_then(|c| c.attached()) == Some(block);
            let allowed = mux
                .block(block)
                .is_some_and(|b| b.input() != InputMode::OwnerOnly || b.lease() == Some(client));
            clients.contains_key(&client) && attached && allowed
        });
        for (client, id) in ended {
            let reason = Some("the opener left the block or lost it".to_owned());
            self.send(client, &Message::CloseForward { id, reason });
        }
    }

    /// Asks the other clients of `client`'s account to show `session`
    /// (C64). Nothing changes here: each target hears
    /// [`Message::SessionShown`], outside the event history so a reconnect
    /// never repeats it, and attaches or not as it chooses. A target behind
    /// on its output is skipped, as a clipboard read is.
    fn show_session(
        &mut self,
        client: ClientId,
        session: rusty_mux_core::SessionId,
        to: ShowTo,
    ) -> Result<Outcome, Refusal> {
        let me = self
            .mux
            .client(client)
            .ok_or(Error::UnknownClient(client))?
            .principal()
            .clone();
        if self.mux.session(session).is_none() {
            return Err(Error::UnknownSession(session).into());
        }
        self.within_rate(client, "show-session")?;
        let same = |this: &Self, id: ClientId| {
            id != client
                && this.has(id, Features::SHOW_SESSION)
                && this.mux.client(id).is_some_and(|c| *c.principal() == me)
        };
        let targets: Vec<ClientId> = match to {
            ShowTo::Client(target) if same(self, target) => vec![target],
            ShowTo::Client(_) => {
                return Err("that client can't be asked: it is another account's, \
                            this one, or can't show sessions"
                    .into());
            }
            ShowTo::Others => {
                let all: Vec<ClientId> = self.mux.clients().map(|c| c.id()).collect();
                all.into_iter().filter(|id| same(self, *id)).collect()
            }
        };
        for target in targets {
            let ready = self
                .clients
                .get(&target)
                .is_some_and(|out| out.queued() <= INPUT_REPORT_LIMIT);
            if ready {
                self.send(
                    target,
                    &Message::SessionShown {
                        session,
                        by: client,
                    },
                );
            }
        }
        Ok(Outcome::Done(None))
    }

    /// Counts one more request of `client` that asks another window to do
    /// something, refused past [`SHOW_LIMIT`] in [`SHOW_PERIOD`].
    fn within_rate(&mut self, client: ClientId, what: &str) -> Result<(), Refusal> {
        let asked = self.shows.entry(client).or_default();
        asked.retain(|at| at.elapsed() < SHOW_PERIOD);
        if asked.len() >= SHOW_LIMIT {
            return Err(format!("at most {SHOW_LIMIT} {what} requests a second").into());
        }
        asked.push(Instant::now());
        Ok(())
    }

    /// Stores the actions `client` can run (C44), replacing the last.
    fn set_actions(&mut self, client: ClientId, actions: Vec<String>) -> Result<Outcome, Refusal> {
        let valid = |name: &String| {
            !name.is_empty()
                && name.len() <= ACTION_NAME_MAX
                && name
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        };
        if actions.len() > ACTIONS_MAX || !actions.iter().all(valid) {
            return Err(format!(
                "set-actions: at most {ACTIONS_MAX} names of 1 to {ACTION_NAME_MAX} bytes                  of a-z, 0-9 and -"
            )
            .into());
        }
        let mut seen = std::collections::HashSet::new();
        if !actions.iter().all(|name| seen.insert(name)) {
            return Err("set-actions: a name is given twice".into());
        }
        self.actions.insert(client, actions);
        Ok(Outcome::Done(None))
    }

    /// Whether `asker` may list and run `target`'s actions (C44): its own
    /// principal's clients, or any when `asker` is the server's own account.
    /// Unlike a disconnect, a session's creator gains nothing.
    fn may_ask_actions(&self, asker: ClientId, target: ClientId) -> bool {
        let (Some(asker), Some(other)) = (self.mux.client(asker), self.mux.client(target)) else {
            return false;
        };
        let asker = asker.principal().id();
        other.principal().id() == asker || self.account.as_ref().is_some_and(|a| a.id() == asker)
    }

    /// The actions `target` told, as one name a line (C44).
    fn list_actions(
        &self,
        client: ClientId,
        req: u64,
        target: ClientId,
    ) -> Result<Outcome, Refusal> {
        if !self.may_ask_actions(client, target) {
            return Err("client-actions: that client is another account's, or gone".into());
        }
        let text = self.actions.get(&target).map_or_else(String::new, |names| {
            names.join(
                "
",
            )
        });
        reply("client-actions", &[Message::Text { req, text }])
    }

    /// Asks `target` to run `action`, one it told (C44). Done once sent.
    fn run_action(
        &mut self,
        client: ClientId,
        target: ClientId,
        action: String,
    ) -> Result<Outcome, Refusal> {
        if client == target {
            return Err("run-client-action: a client can't ask itself".into());
        }
        if !self.may_ask_actions(client, target) || !self.has(target, Features::CLIENT_ACTIONS) {
            return Err("run-client-action: that client is another account's,                         can't run actions, or is gone"
                .into());
        }
        if !self
            .actions
            .get(&target)
            .is_some_and(|names| names.contains(&action))
        {
            return Err(format!("run-client-action: that client has no action `{action}`").into());
        }
        self.within_rate(client, "run-client-action")?;
        let ready = self
            .clients
            .get(&target)
            .is_some_and(|out| out.queued() <= INPUT_REPORT_LIMIT);
        if !ready {
            return Err("run-client-action: that client is not keeping up".into());
        }
        self.send(target, &Message::ActionRun { action, by: client });
        Ok(Outcome::Done(None))
    }

    /// A lease holder's answer to a clipboard read (C54): the OSC 52 reply
    /// the program asked for, written as the holder's input, so the lease
    /// rule and the owner's report apply. A denial is an empty answer.
    fn clipboard_reply(
        &mut self,
        client: ClientId,
        req: u64,
        block: BlockId,
        selection: Selection,
        data: Option<Vec<u8>>,
    ) -> Result<Outcome, Refusal> {
        let data = data.unwrap_or_default();
        if data.len() > MAX_CLIPBOARD {
            return Err(format!("a clipboard answer is at most {MAX_CLIPBOARD} bytes").into());
        }
        self.mux
            .authorize_input(client, block)
            .map_err(Refusal::from)?;
        let key = (block, selection == Selection::Primary);
        let waiting = self
            .reads
            .get(&key)
            .is_some_and(|(asked, at)| *asked == client && at.elapsed() < CLIPBOARD_WAIT);
        if !waiting {
            return Err(format!("no {} read of block {block} is waiting", selection.name()).into());
        }
        self.reads.remove(&key);
        let target = match selection {
            Selection::Clipboard => 'c',
            Selection::Primary => 'p',
        };
        let reply = format!(
            "\x1b]52;{target};{}\x07",
            rusty_base64::encode_standard(&data)
        );
        self.input(client, req, block, reply.into_bytes())
    }

    /// Asks `block`'s lease holder for each clipboard `reads` (C54), when
    /// it can answer and is not behind on its output; otherwise the read
    /// goes unanswered. The server never answers one itself.
    fn ask_clipboard(&mut self, block: BlockId, reads: Vec<Selection>) {
        let Some(holder) = self.mux.block(block).and_then(|b| b.lease()) else {
            return;
        };
        let ready = self.has(holder, Features::CLIPBOARD)
            && self
                .clients
                .get(&holder)
                .is_some_and(|out| out.queued() <= INPUT_REPORT_LIMIT);
        if !ready {
            return;
        }
        // One read per selection at a time: a program looping on the query
        // can't flood the holder, and its answer can't arrive late.
        self.reads
            .retain(|_, (_, at)| at.elapsed() < CLIPBOARD_WAIT);
        for selection in reads {
            let key = (block, selection == Selection::Primary);
            if self
                .reads
                .get(&key)
                .is_some_and(|(asked, _)| *asked == holder)
            {
                continue;
            }
            self.reads.insert(key, (holder, Instant::now()));
            self.send(holder, &Message::ClipboardRead { block, selection });
        }
    }

    /// A new association for the client to move its connections onto,
    /// whose streams are the client's principal's. The key travels only in
    /// this reply, inside the client's connection.
    fn open_datagram(&self, client: ClientId, req: u64) -> Result<Outcome, Refusal> {
        let registry = self.datagrams.as_ref().ok_or("no UDP listener")?;
        let asking = self.mux.client(client).ok_or("unknown client")?;
        if self.lifetimes.life.is_some() && asking.transport() == Transport::Datagram {
            return Err("a new association is asked for over a socket connection".into());
        }
        let principal = asking.principal().clone();
        if is_tailnet(&principal) {
            return Err("a tailnet peer has no UDP".into());
        }
        let (port, id, key) = registry.offer(Instant::now(), principal)?;
        reply(
            "open datagram",
            &[Message::Datagram {
                req,
                port,
                id,
                key: DatagramKey(key),
            }],
        )
    }

    /// Fails unless `client` negotiated `feature`, which `what` needs.
    /// A layout edit, for a client that negotiated them.
    fn edit(
        &mut self,
        client: ClientId,
        what: &str,
        edit: impl FnOnce(&mut Mux) -> Result<(), rusty_mux_core::Error>,
    ) -> Result<Outcome, Refusal> {
        self.edit_needing(Features::LAYOUT_EDIT, client, what, edit)
    }

    /// A layout change for a client that negotiated `feature`.
    fn edit_needing(
        &mut self,
        feature: Features,
        client: ClientId,
        what: &str,
        edit: impl FnOnce(&mut Mux) -> Result<(), rusty_mux_core::Error>,
    ) -> Result<Outcome, Refusal> {
        self.require(client, feature, what).and_then(|()| {
            edit(&mut self.mux)
                .map(|()| Outcome::Done(None))
                .map_err(Refusal::from)
        })
    }

    /// Sends `signal` to `block`'s program group, for its owner (C76).
    #[cfg(target_os = "linux")]
    fn signal_block(
        &self,
        client: ClientId,
        block: BlockId,
        signal: rusty_mux_proto::BlockSignal,
    ) -> Result<Outcome, Refusal> {
        self.owner_only(client, block)?;
        let live = self.running(block)?;
        live.process
            .signal(signal)
            .map_err(|e| format!("signalling the block's program: {e}"))?;
        Ok(Outcome::Done(None))
    }

    /// Closes `block`'s PTY and waits for its program, never killing it,
    /// for its owner (C76). The block is read-only from now on; once the
    /// program exits, [`Self::exited`] keeps a held block and closes any
    /// other, as for a program that exits by itself.
    #[cfg(target_os = "linux")]
    fn release_block(
        &mut self,
        shared: &Shared,
        client: ClientId,
        block: BlockId,
    ) -> Result<Outcome, Refusal> {
        self.owner_only(client, block)?;
        self.running(block)?;
        let rt = self
            .blocks
            .get_mut(&block)
            .ok_or(rusty_mux_core::Error::UnknownBlock(block))?;
        let live = rt.live.take().ok_or(EXITED)?;
        // Saved and restored read-only from now on (D72).
        rt.started.read_only = true;
        rt.unsaved = true;
        rt.released = true;
        live.reader.abort();
        // A write already under way on another connection holds the master
        // too: it gives it up now, so the master closes with this drop.
        live.revoke.fire();
        live.pty.release();
        drop(live.pty);
        self.end_echo(block);
        // Disarmed here, before any future holds it: a task dropped unpolled
        // must not kill the program either.
        let Some(released) = live.process.release() else {
            return Ok(Outcome::Done(None));
        };
        let shared = shared.clone();
        rusty_tokio::task::spawn_local(async move {
            let status = released.wait().await;
            shared.borrow_mut().exited(block, status);
        });
        Ok(Outcome::Done(None))
    }

    /// `block`'s running program, or why there is none.
    #[cfg(target_os = "linux")]
    fn running(&self, block: BlockId) -> Result<&Live, Refusal> {
        let rt = self
            .blocks
            .get(&block)
            .ok_or(rusty_mux_core::Error::UnknownBlock(block))?;
        rt.live.as_ref().ok_or_else(|| EXITED.into())
    }

    /// Refuses `client` unless `block` has an owner and it is `client`:
    /// signal and release reach only an owned block, for its owner, so a
    /// block made without `own` behaves as before (C76, D230). Unlike
    /// [`Self::owns`], an unowned block is refused too.
    #[cfg(target_os = "linux")]
    fn owner_only(&self, client: ClientId, block: BlockId) -> Result<(), Refusal> {
        let target = self
            .mux
            .block(block)
            .ok_or(rusty_mux_core::Error::UnknownBlock(block))?;
        if target.owner().is_none() {
            return Err(format!(
                "block {block} has no owner: only an owned block's owner may signal or release it"
            )
            .into());
        }
        self.mux
            .authorize_owner(client, block)
            .map_err(Refusal::from)
    }

    /// Refuses unless `client` may change each of `blocks`: nobody else
    /// owns it and it is not orphaned (C46). An unknown block is left for
    /// the request itself to report.
    fn owns(
        &self,
        client: ClientId,
        blocks: impl IntoIterator<Item = BlockId>,
    ) -> Result<(), Refusal> {
        blocks
            .into_iter()
            .try_for_each(|block| match self.mux.authorize_owner(client, block) {
                Err(rusty_mux_core::Error::UnknownBlock(_)) => Ok(()),
                result => result,
            })
            .map_err(Refusal::from)
    }

    /// Refuses a launch `client` did not negotiate: any at all without
    /// `LAUNCH`, an owned one without `OWNERSHIP`, an exact environment or
    /// passed descriptors without `AGENT_LAUNCH`. Returns the descriptors
    /// the launch takes, which must be exactly those its frame passed.
    fn check_launch(
        &self,
        client: ClientId,
        launch: &Launch,
        passed: Passed,
    ) -> Result<Vec<Fd>, Refusal> {
        if launch.env.is_some() || launch.fds > 0 {
            self.require(client, Features::AGENT_LAUNCH, "an agent launch")?;
        }
        if let Some(env) = &launch.env {
            check_env(env)?;
        }
        let fds = passed_fds(launch.fds, passed)?;
        if *launch != Launch::default() {
            self.require(client, Features::LAUNCH, "a launch")?;
        }
        if launch.own {
            self.require(client, Features::OWNERSHIP, "an owned launch")?;
        }
        if let Some(ty) = &launch.block_type {
            self.require(
                client,
                Features::BLOCK_PLUGINS,
                "a launch of a plugin's type",
            )?;
            if self.config.plugins.find(ty).is_none() {
                return Err(format!("bad_launch(type): no plugin serves the type `{ty}`").into());
            }
            if launch.program.is_some()
                || launch.cwd.is_some()
                || launch.env.is_some()
                || launch.fds > 0
                || launch.workspace_of.is_some()
                || launch.input == InputMode::OwnerOnly
            {
                return Err(
                    "bad_launch(type): a plugin's block takes no program, cwd, environment,                      descriptors, workspace or owner-only input"
                        .into(),
                );
            }
        }
        if let Some(key) = &launch.key {
            self.require(client, Features::LAUNCH_KEY, "a launch with a key")?;
            if let Some(block) = self.block_with_key(key) {
                return Err(format!("bad_launch(key): the key is already on block {block}").into());
            }
        }
        if launch.hold {
            self.require(client, Features::HOLD, "a held launch")?;
        }
        if launch.agent.is_some() {
            self.require(client, Features::AGENT_META, "a launch naming an agent")?;
        }
        if launch.workspace_of.is_some() {
            self.require(
                client,
                Features::LAUNCH_IN_WORKSPACE,
                "a launch in a block's workspace",
            )?;
            if launch.cwd.is_some() {
                return Err(
                    "bad_launch(workspace_of): a launch names a cwd or a workspace, not both"
                        .into(),
                );
            }
        }
        if launch.input == InputMode::OwnerOnly {
            self.require(client, Features::INPUT_GATE, "an owner-only launch")?;
            if !launch.own {
                return Err("bad_launch(input): an owner-only block must be owned".into());
            }
        }
        Ok(fds)
    }

    /// A client's entry in a listing: with its principal, transport and
    /// whether it can be asked to show a session, which a client without
    /// [`Features::IDENTITY`] skips.
    fn client_entry(&self, client: &rusty_mux_core::Client) -> Entry {
        Entry::Client {
            client: client.id(),
            name: client.name().to_owned(),
            attached: client.attached(),
            principal: Some(client.principal().clone()),
            transport: Some(client.transport()),
            showable: Some(self.has(client.id(), Features::SHOW_SESSION)),
        }
    }

    /// Whether `client` negotiated `feature`.
    fn has(&self, client: ClientId, feature: Features) -> bool {
        self.features
            .get(&client)
            .is_some_and(|f| f.contains(feature))
    }

    fn require(&self, client: ClientId, feature: Features, what: &str) -> Result<(), Refusal> {
        if self.has(client, feature) {
            return Ok(());
        }
        Err(format!("{what} requires feature bits {:#x}", feature.bits()).into())
    }

    /// Runs block method `method` on `block`, after checking its arguments
    /// against the catalog.
    fn block_call(
        &mut self,
        client: ClientId,
        req: u64,
        block: BlockId,
        method: &str,
        args: Vec<(String, Value)>,
    ) -> Result<Outcome, Refusal> {
        self.mux
            .authorize_attach(client, block)
            .map_err(Refusal::from)?;
        self.blocks
            .get_mut(&block)
            .ok_or(rusty_mux_core::Error::UnknownBlock(block))?
            .rouse()
            .map_err(Refusal::from)?;
        let rt = &self.blocks[&block];
        if let Some(plugin) = rt.plugin.as_ref().filter(|p| {
            method
                .strip_prefix(p.ty())
                .is_some_and(|rest| rest.starts_with('.'))
        }) {
            let bare = method[plugin.ty().len() + 1..].to_owned();
            let (caller, known) = (plugin.caller(), plugin.describes(&bare));
            return self.plugin_call(client, block, (method, known), bare, caller, args);
        }
        let unknown = || Refusal {
            reason: format!("terminal blocks have no method `{method}`"),
            code: Some(Code::MethodNotFound),
        };
        let found = schema::block_method(method).ok_or_else(unknown)?;
        // Moves each value under its parameter's name, so nothing is copied
        // before the catalog has checked it; an unknown name stops here.
        let mut named = vec![("block", Value::Id(block.uuid()))];
        for (name, value) in args {
            let param = found
                .params
                .iter()
                .find(|p| p.name == name)
                .ok_or_else(|| format!("{method}: {}", CallError::UnknownParam(name)))?;
            named.push((param.name, value));
        }
        found
            .request(req, &named)
            .map_err(|e| format!("{method}: {e}"))?;
        self.require(
            client,
            found.needs_for(named.iter().map(|(name, _)| *name)),
            method,
        )?;
        let text = match found.name {
            "terminal.format" => terminal::format(&rt.grid, capture(&named), REPLY_MAX)
                .ok_or_else(|| format!("{method} reply exceeds {REPLY_MAX} bytes"))?,
            "terminal.history" => history(rt.spool.as_ref(), &rt.grid, &named)?,
            "terminal.prompts" => terminal::prompts(&rt.grid),
            "terminal.find" => {
                let query = match named.iter().find(|(name, _)| *name == "query") {
                    Some((_, Value::Text(query))) => query,
                    _ => return Err(format!("{method}: missing query").into()),
                };
                let limit = named
                    .iter()
                    .find_map(|(name, value)| match value {
                        Value::Lines(n) if *name == "limit" => Some(*n),
                        _ => None,
                    })
                    .unwrap_or(terminal::FIND_DEFAULT);
                if query.chars().count() > terminal::FIND_QUERY_MAX {
                    return Err(format!(
                        "{method}: query is over {} characters",
                        terminal::FIND_QUERY_MAX
                    )
                    .into());
                }
                terminal::find(&rt.grid, query, limit, REPLY_MAX - REPLY_FRAME)
            }
            // Image bytes follow screen visibility (D394): `authorize_attach`
            // above is the whole check, and no lease is taken.
            "terminal.blob-read" => terminal::blob(
                &rt.grid,
                lines(&named, "image"),
                lines(&named, "offset"),
                named
                    .iter()
                    .find_map(|(n, v)| match v {
                        Value::Lines(len) if *n == "length" => Some(*len),
                        _ => None,
                    })
                    .unwrap_or(terminal::BLOB_MAX),
            )
            .map_err(|e| format!("{method}: {e}"))?,
            "terminal.send-keys" => {
                self.mux
                    .authorize_input(client, block)
                    .map_err(Refusal::from)?;
                let keys = match named.iter().find(|(name, _)| *name == "key") {
                    Some((_, Value::Words(keys))) => keys,
                    _ => return Err(format!("{method}: missing key").into()),
                };
                let data = keys::encode(keys, rt.grid.app_cursor_keys)
                    .map_err(|e| format!("{method}: {e}"))?;
                let live = rt.live()?;
                let (pty, revoke) = (live.pty.clone(), live.revoke.clone());
                let report = self.reporting(client, block)?;
                self.check_input_rate(client, data.len())?;
                return Ok(Outcome::Write(PtyWrite {
                    pty,
                    revoke,
                    data,
                    key: None,
                    report,
                }));
            }
            "terminal.pwd" => terminal::pwd(&rt.grid, rt.pid())
                .ok_or("the program's working directory is unknown")?,
            "terminal.workspace-list" => {
                // The same lease rule as `terminal.list-dir` (D316); the
                // root is the directory the program was launched in, not
                // where it has since moved (D337).
                self.mux
                    .authorize_input(client, block)
                    .map_err(Refusal::from)?;
                let root = rt
                    .started
                    .workspace()
                    .ok_or("the workspace root is unknown after a server restart")?
                    .clone();
                let path = named.iter().find_map(|(n, v)| match (*n, v) {
                    ("path", Value::Text(p)) => Some(p.as_str()),
                    _ => None,
                });
                let path = path.map(str::to_owned);
                let lister = self.lister.clone();
                return Ok(Outcome::Blocking {
                    method: "terminal.workspace-list",
                    work: Box::new(move || lister(None, path.as_deref(), Some(&root))),
                });
            }
            "terminal.workspace-stat" | "terminal.workspace-touched" => {
                // `git status` runs the repository's own filters as the
                // server's account, and an agent's jail does not hold the
                // server: refused on agent blocks, as upload and download.
                if found.name == "terminal.workspace-touched" {
                    rt.refuse_agent("terminal.workspace-touched")?;
                }
                // As `terminal.workspace-list`: the lease, and the held
                // launch directory as the root (D337).
                self.mux
                    .authorize_input(client, block)
                    .map_err(Refusal::from)?;
                let root = rt
                    .started
                    .workspace()
                    .ok_or("the workspace root is unknown after a server restart")?
                    .clone();
                let path = named.iter().find_map(|(n, v)| match (*n, v) {
                    ("path", Value::Text(p)) => Some(p.clone()),
                    _ => None,
                });
                let name = found.name;
                return Ok(Outcome::Blocking {
                    method: name,
                    work: Box::new(move || match name {
                        "terminal.workspace-stat" => {
                            listing::stat(&root, path.as_deref().unwrap_or(""))
                        }
                        _ => listing::touched(&root),
                    }),
                });
            }
            "terminal.workspace-touched-by" => {
                // No `git` runs and nothing the agent wrote is executed, so
                // an agent's block is answered (D381); the lease and the held
                // launch directory are as for the other workspace calls.
                self.mux
                    .authorize_input(client, block)
                    .map_err(Refusal::from)?;
                let root = rt
                    .started
                    .workspace()
                    .ok_or("the workspace root is unknown after a server restart")?
                    .clone();
                let bases = self.config.git_bases.clone();
                return Ok(Outcome::Blocking {
                    method: "terminal.workspace-touched-by",
                    work: Box::new(move || attribution::touched_by(&root, &bases)),
                });
            }
            "terminal.list-dir" => {
                // It shows the host's files as the server's account, so it
                // takes what typing into the block takes: the lease, which
                // a watch-only grant (C14) never holds.
                self.mux
                    .authorize_input(client, block)
                    .map_err(Refusal::from)?;
                let base = terminal::pwd(&rt.grid, rt.pid());
                let path = named.iter().find_map(|(n, v)| match (*n, v) {
                    ("path", Value::Text(p)) => Some(p.as_str()),
                    _ => None,
                });
                let path = path.map(str::to_owned);
                let lister = self.lister.clone();
                return Ok(Outcome::Blocking {
                    method: "terminal.list-dir",
                    work: Box::new(move || lister(base.as_deref(), path.as_deref(), None)),
                });
            }
            "terminal.download" => {
                rt.refuse_agent("terminal.download")?;
                // It reads any file the server's account can, as list-dir
                // lists any directory: the lease, which a watch-only grant
                // (C14) never holds.
                self.mux
                    .authorize_input(client, block)
                    .map_err(Refusal::from)?;
                let base = terminal::pwd(&rt.grid, rt.pid());
                let path = named.iter().find_map(|(n, v)| match (*n, v) {
                    ("path", Value::Text(p)) => Some(p.clone()),
                    _ => None,
                });
                let offset = lines(&named, "offset");
                // The configured directory, not the opened store's: a store that failed
                // to open still leaves its directory out of reach.
                let private = self.config.state_dir.clone();
                // The config file, the TLS key, the tokens and the allowlist
                // are as secret as the state directory.
                let keep = self.config.protected.clone();
                let path = path.ok_or("terminal.download: missing path")?;
                return Ok(Outcome::Blocking {
                    method: "terminal.download",
                    work: Box::new(move || {
                        download::read(base.as_deref(), &path, offset, private.as_deref(), &keep)
                    }),
                });
            }
            "terminal.upload" => {
                rt.refuse_agent("terminal.upload")?;
                // It writes to the server's disk, so it takes the lease.
                self.mux
                    .authorize_input(client, block)
                    .map_err(Refusal::from)?;
                return Ok(Outcome::Blocking {
                    method: "terminal.upload",
                    work: self.upload(block, &named)?,
                });
            }
            "terminal.title" => rt.grid.title.clone(),
            "terminal.status" => rt.status.shown().bodies().join("\n"),
            "terminal.process" => {
                let live = rt.live()?;
                let pid = live.process.pid().ok_or("the program has exited")?;
                process::text(&live.pty.processes(pid))
            }
            "terminal.ports" => {
                let live = rt.live()?;
                let pid = live.process.pid().ok_or("the program has exited")?;
                ports::text(&ports::listening(pid))
            }
            "terminal.size" => format!("{}x{}", rt.grid.cols, rt.grid.rows),
            "terminal.reset" => {
                self.mux
                    .authorize_input(client, block)
                    .map_err(Refusal::from)?;
                // A client without the bit was built before CAN ended an OSC
                // string: its copy would act on what the program left
                // unfinished and miss the RIS, or both.
                let older = self.attached(block).into_iter().any(|c| {
                    !(self.features.get(&c)).is_some_and(|f| f.contains(Features::TERMINAL_CONTROL))
                });
                if older {
                    return Err(format!(
                        "{method}: a client attached to this block is too old to reset \
                         its terminal safely; detach it or update it"
                    )
                    .into());
                }
                self.inject(block, terminal::RESET);
                return Ok(Outcome::Done(None));
            }
            "terminal.modes" => terminal::modes(&rt.grid),
            "terminal.report-status" => {
                // It writes the block's status, so a watch-only grant (C14)
                // may not; a client without the lease still may (agent hooks).
                if self.mux.block(block).is_some_and(|b| b.is_watching(client)) {
                    return Err(rusty_mux_core::Error::NoLease { client, block }.into());
                }
                return self.report_status(block, &named);
            }
            "terminal.shell" => {
                // A held or restored block's program is gone (C78), and so
                // is one whose child was just reaped, whichever is seen.
                let running = rt
                    .live
                    .as_ref()
                    .and_then(|live| Some((live.process.pid()?, live)));
                let activity = match running {
                    None => "exited",
                    Some((pid, live)) => process::activity(pid, live.pty.foreground()),
                };
                terminal::shell(&rt.grid, &rt.started.program, activity)
            }
            "terminal.set-theme" | "terminal.clear" => {
                self.mux
                    .authorize_input(client, block)
                    .map_err(Refusal::from)?;
                // Bytes added inside the program's unfinished sequence would
                // end it early and leave its rest on the screen as text.
                if !rt.parser.ground() {
                    return Err(format!(
                        "{method}: the program left an escape sequence unfinished; \
                         try again, or reset the terminal"
                    )
                    .into());
                }
                let bytes = match found.name {
                    "terminal.clear" => terminal::CLEAR.to_vec(),
                    _ => terminal::theme(
                        &ThemeChange::from_args(&named).map_err(|e| format!("{method}: {e}"))?,
                    ),
                };
                self.inject(block, &bytes);
                return Ok(Outcome::Done(None));
            }
            _ => return Err(unknown()),
        };
        reply(method, &[Message::Text { req, text }])
    }

    /// Records the principal of `client`, which created `session`, as its
    /// creator (D164).
    fn record_creator(
        &mut self,
        session: rusty_mux_core::SessionId,
        client: ClientId,
    ) -> Result<(), rusty_mux_core::Error> {
        let Some(principal) = self.mux.client(client).map(|c| c.principal().clone()) else {
            return Ok(());
        };
        self.mux.set_creator(session, principal)
    }

    /// `client`'s principal as the audit log names it.
    fn who(&self, client: ClientId) -> String {
        self.mux
            .client(client)
            .map_or_else(String::new, |c| c.principal().id().to_owned())
    }

    /// Writes one audit entry, if the log is on.
    fn audit(&mut self, event: &str, fields: &[(&str, &dyn std::fmt::Display)]) {
        if let Some(audit) = &mut self.audit {
            audit.record(now_ms(), event, fields);
        }
    }

    /// Audits the security-relevant events: who connected, attached, took a
    /// connection over, held a lease, was granted or shared, opened a block.
    fn audit_event(&mut self, event: &Event) {
        if self.audit.is_none() {
            return;
        }
        let until = |u: &Option<u64>| u.map_or_else(String::new, |u| u.to_string());
        let holder = |holder: Option<ClientId>| holder.map_or_else(String::new, |c| c.to_string());
        match event {
            Event::ClientConnected { client, principal } => {
                let who = principal.as_ref().map_or("", |p| p.id());
                self.audit("connect", &[("client", client), ("principal", &who)]);
            }
            Event::ClientDisconnected { client } => self.audit("disconnect", &[("client", client)]),
            Event::ClientConnectionChanged {
                client,
                principal,
                transport,
            } => self.audit(
                "takeover",
                &[
                    ("client", client),
                    ("principal", &principal.id()),
                    ("transport", &format!("{transport:?}")),
                ],
            ),
            Event::Attached { client, block } | Event::Detached { client, block } => {
                let name = if matches!(event, Event::Attached { .. }) {
                    "attach"
                } else {
                    "detach"
                };
                let who = self.who(*client);
                self.audit(
                    name,
                    &[("client", client), ("principal", &who), ("block", block)],
                );
            }
            Event::LeaseChanged { block, holder: h } => {
                let who = h.map_or_else(String::new, |c| self.who(c));
                self.audit(
                    "lease",
                    &[
                        ("block", block),
                        ("holder", &holder(*h)),
                        ("principal", &who),
                    ],
                );
            }
            Event::GrantChanged {
                block,
                client,
                until: u,
            } => {
                let name = if u.is_some() { "grant" } else { "grant-end" };
                self.audit(
                    name,
                    &[("block", block), ("client", client), ("until", &until(u))],
                );
            }
            Event::ShareChanged {
                session,
                client,
                until: u,
            } => {
                let name = if u.is_some() { "share" } else { "share-end" };
                self.audit(
                    name,
                    &[
                        ("session", session),
                        ("client", client),
                        ("until", &until(u)),
                    ],
                );
            }
            Event::BlockCreated { block, .. } => {
                let owner = self
                    .mux
                    .block(*block)
                    .and_then(|b| b.owner())
                    .and_then(|o| o.client());
                self.audit("block-open", &[("block", block), ("owner", &holder(owner))]);
            }
            _ => {}
        }
    }

    /// Records a refusal by a production limit and returns it as the failure.
    fn limited(&mut self, client: ClientId, limit: crate::controls::Limit) -> Refusal {
        let who = self.who(client);
        self.audit(
            "limit",
            &[
                ("client", &client),
                ("principal", &who),
                ("limit", &limit.what),
            ],
        );
        limit.into()
    }

    /// Whether `client`'s principal may start another session (C23).
    fn check_session_limit(&mut self, client: ClientId) -> Result<(), Refusal> {
        let me = self.mux.client(client).map(|c| c.principal().clone());
        let mine = self
            .mux
            .sessions()
            .filter(|s| s.creator().is_some() && s.creator() == me.as_ref())
            .count();
        let all = self.mux.sessions().count();
        let checked = self.config.controls.check_session(all, mine);
        checked.map_err(|limit| self.limited(client, limit))
    }

    /// Whether `session` may take another block (C23): the server's total,
    /// and the quota of the principal that created `session`, whose count
    /// the new block raises whoever asks (a guest in another's session
    /// spends the session owner's share, not a share of its own).
    fn check_block_limit(
        &mut self,
        client: ClientId,
        session: rusty_mux_core::SessionId,
    ) -> Result<(), Refusal> {
        let me = self.mux.session(session).and_then(|s| s.creator().cloned());
        let mine = self
            .blocks
            .keys()
            .filter_map(|b| self.mux.block(*b))
            .filter_map(|b| self.mux.window(b.window()))
            .filter_map(|w| self.mux.session(w.session()))
            .filter(|s| s.creator().is_some() && s.creator() == me.as_ref())
            .count();
        let checked = self.config.controls.check_block(self.blocks.len(), mine);
        checked.map_err(|limit| self.limited(client, limit))
    }

    /// Spends `bytes` of `client`'s input budget (C23), or refuses with how
    /// long to wait.
    fn check_input_rate(&mut self, client: ClientId, bytes: usize) -> Result<(), Refusal> {
        let (now, controls) = (Instant::now(), self.config.controls);
        let bucket = self
            .buckets
            .entry(client)
            .or_insert_with(|| crate::controls::Bucket::new(&controls, now));
        let Err(wait) = bucket.take(&controls, now, bytes) else {
            return Ok(());
        };
        let limit = crate::controls::Limit {
            what: "input-rate",
            max: controls.input_rate,
        };
        let mut refusal = self.limited(client, limit);
        refusal.reason = format!(
            "{} bytes/s; try again in {} ms",
            refusal.reason,
            wait.as_millis() + 1
        );
        Err(refusal)
    }

    /// Ends `target`'s connection for `client`, as the budget does a slow
    /// client's. A client cannot end its own, since its reply would be lost
    /// with the connection, nor an owner's (C46). Otherwise the server's
    /// own account may end any; another principal only its own principal's
    /// connections and those attached to a session it created (D161, D164).
    fn disconnect_other(&mut self, client: ClientId, target: ClientId) -> Result<Outcome, Refusal> {
        if target == client {
            return Err("a client cannot disconnect itself; close the connection instead".into());
        }
        if !self.clients.contains_key(&target) && !self.orphans.contains_key(&target) {
            return Err(rusty_mux_core::Error::UnknownClient(target).into());
        }
        // An owner's connection is its owner's to end (C46).
        if self.mux.owns_any(target) {
            return Err(
                format!("client {target} owns blocks; only it may end its connection").into(),
            );
        }
        if !self.may_disconnect(client, target) {
            return Err(format!(
                "client {target} belongs to another account; only it, its session's \
                 creator or the server's own account may disconnect it"
            )
            .into());
        }
        self.drop_client(target);
        Ok(Outcome::Done(None))
    }

    /// Whether `client`'s principal may end `target`'s connection: it is
    /// the server's own account, `target`'s principal, or the creator of
    /// the session `target` is attached to.
    fn may_disconnect(&self, client: ClientId, target: ClientId) -> bool {
        let (Some(asker), Some(other)) = (self.mux.client(client), self.mux.client(target)) else {
            return false;
        };
        let asker = asker.principal().id();
        if self.account.as_ref().is_some_and(|a| a.id() == asker) || other.principal().id() == asker
        {
            return true;
        }
        self.mux
            .session_of_client(target)
            .and_then(|session| session.creator())
            .is_some_and(|creator| creator.id() == asker)
    }

    /// Every session, window and block, in creation order, each parent
    /// before its children; then, for a `client` with
    /// [`Features::LABELS`], every client.
    fn list(&self, client: ClientId, req: u64) -> Result<Outcome, Refusal> {
        let mut entries = Vec::new();
        for session in self.mux.sessions() {
            entries.push(Entry::Session {
                session: session.id(),
                name: session.name().to_owned(),
                active: session.active(),
                generated: session.generated(),
            });
            for window in session.windows().iter().filter_map(|w| self.mux.window(*w)) {
                entries.push(Entry::Window {
                    window: window.id(),
                    session: session.id(),
                    name: window.name().to_owned(),
                    layout: window.layout().cloned(),
                    zoomed: window.zoomed(),
                    // A client without floats is told of a tile only.
                    focused: window
                        .focused()
                        .filter(|b| {
                            self.has(client, Features::FLOATS) || !self.floats_on(window.id(), *b)
                        })
                        .or_else(|| window.layout().and_then(|l| l.blocks().first().copied())),
                });
                if !window.floats().is_empty() && self.has(client, Features::FLOATS) {
                    entries.push(Entry::Floats {
                        window: window.id(),
                        floats: window.floats().to_vec(),
                    });
                }
                for block in window.blocks().iter().filter_map(|b| self.mux.block(*b)) {
                    entries.push(Entry::Block {
                        block: block.id(),
                        window: window.id(),
                        size: block.size(),
                        holder: block.lease(),
                        title: self
                            .blocks
                            .get(&block.id())
                            .map(|rt| rt.grid.title.clone())
                            .unwrap_or_default(),
                        name: block.name().to_owned(),
                        owner: block.owner().map(|o| match o.client() {
                            Some(client) => Ownership::Client(client),
                            None => Ownership::Orphaned,
                        }),
                        input: block.input(),
                        exited: self
                            .blocks
                            .get(&block.id())
                            .is_some_and(|rt| rt.live.is_none()),
                    });
                    if let Some(key) = self.blocks.get(&block.id()).and_then(|rt| rt.key.clone())
                        && self.has(client, Features::LAUNCH_KEY)
                    {
                        entries.push(Entry::LaunchKey {
                            block: block.id(),
                            key,
                        });
                    }
                    if let Some(meta) = self.blocks.get(&block.id()).and_then(|rt| rt.agent.clone())
                        && self.has(client, Features::AGENT_META)
                    {
                        entries.push(Entry::Agent {
                            block: block.id(),
                            meta,
                        });
                    }
                }
            }
        }
        if self
            .features
            .get(&client)
            .is_some_and(|f| f.contains(Features::LABELS))
        {
            entries.extend(self.mux.clients().map(|c| self.client_entry(c)));
        }
        let mut messages: Vec<Message> = entries
            .into_iter()
            .map(|entry| Message::Entry { req, entry })
            .collect();
        messages.push(Message::Done { req, created: None });
        reply("list", &messages)
    }

    /// The block launched with `key` (D691), live or held.
    fn block_with_key(&self, key: &str) -> Option<BlockId> {
        self.blocks
            .iter()
            .find_map(|(id, rt)| (rt.key.as_deref() == Some(key)).then_some(*id))
    }

    /// The recent API calls, to the server's own account only: other
    /// callers' principals and timings are not theirs to read (C67).
    fn api_history(&self, client: ClientId, req: u64) -> Result<Outcome, Refusal> {
        let me = self
            .mux
            .client(client)
            .ok_or(rusty_mux_core::Error::UnknownClient(client))?;
        if !self
            .account
            .as_ref()
            .is_some_and(|a| a.id() == me.principal().id())
        {
            return Err("api-history: only the server's own account may read it".into());
        }
        let text = self.calls.render();
        reply("api-history", &[Message::Text { req, text }])
    }

    /// The plugins' described types (C66): each is started for its `Describe`
    /// and hung up, off the server's thread.
    fn block_types(&self) -> Result<Outcome, Refusal> {
        let defs = self.config.plugins.defs();
        Ok(Outcome::Blocking {
            method: "block-types",
            work: Box::new(move || Ok(plugin::describe_all(&defs))),
        })
    }

    /// The caller's own client entry.
    fn whoami(&self, client: ClientId, req: u64) -> Result<Outcome, Refusal> {
        let me = self
            .mux
            .client(client)
            .ok_or(rusty_mux_core::Error::UnknownClient(client))?;
        let messages = [
            Message::Entry {
                req,
                entry: self.client_entry(me),
            },
            Message::Done { req, created: None },
        ];
        reply("whoami", &messages)
    }

    /// Starts a block beside `target`, sized as its part of `target`.
    fn split(
        &mut self,
        shared: &Shared,
        client: ClientId,
        target: BlockId,
        side: Side,
        launch: &Launch,
        fds: Vec<Fd>,
    ) -> Result<Outcome, Refusal> {
        let size = self.mux.split_size(target, side)?;
        let window = self
            .mux
            .block(target)
            .ok_or(rusty_mux_core::Error::UnknownBlock(target))?
            .window();
        self.create_block(
            shared,
            client,
            window,
            size,
            launch,
            fds,
            Some((target, side)),
        )
    }

    /// Starts a block in `window`, placed by the model, or beside the
    /// block `beside` names; owned by `client` if `launch` says so, its
    /// program given `fds` (C75).
    #[allow(clippy::too_many_arguments)]
    fn create_block(
        &mut self,
        shared: &Shared,
        client: ClientId,
        window: WindowId,
        size: Size,
        launch: &Launch,
        fds: Vec<Fd>,
        beside: Option<(BlockId, Side)>,
    ) -> Result<Outcome, Refusal> {
        if self.stopping {
            return Err(String::from("the server is stopping").into());
        }
        validate_size(size)?;
        let session = self
            .mux
            .window(window)
            .ok_or(rusty_mux_core::Error::UnknownWindow(window))?
            .session();
        self.check_block_limit(client, session)?;
        if let Some(ty) = &launch.block_type {
            return self.create_plugin_block(shared, client, window, size, launch, ty, beside);
        }
        let config = launched(&self.config, launch)?;
        // The id is chosen first so the program starts knowing it.
        let block = BlockId::from_uuid(Uuid::new_v4());
        // The program starts in the very directory the workspace holds: the
        // spawn changes into the held descriptor, not the configured path, so
        // the two cannot name different directories. Where it can't be held,
        // the program starts at the path and the workspace stays unknown.
        let mut spawn = config.clone();
        let (workspace, cwd) = match launch.workspace_of {
            // Another block's held directory, by handle (D378): never the
            // configured path, so where it can't be entered the launch is
            // refused, not started somewhere else.
            Some(source) => {
                let (workspace, cwd) = self.workspace_of(client, source)?;
                spawn.cwd = workspace
                    .spawn_cwd()
                    .ok_or("the workspace cannot be entered here")?
                    .into();
                (workspace, cwd)
            }
            None => {
                let mut workspace = listing::Workspace::open(std::path::Path::new(&config.cwd));
                match workspace.spawn_cwd() {
                    Some(held) => spawn.cwd = held.into(),
                    None => workspace = listing::Workspace::default(),
                }
                (workspace, config.cwd.to_string_lossy().into_owned())
            }
        };
        let started = Started {
            shell: launch.program.is_none(),
            read_only: false,
            program: config.program.to_string_lossy().into_owned(),
            args: config
                .args
                .iter()
                .map(|a| a.to_string_lossy().into_owned())
                .collect(),
            cwd,
            workspace,
        };
        let rt = self.start(Start {
            block,
            session,
            window,
            size,
            config: &spawn,
            started,
            owned: launch.own,
            env: launch.env.as_deref(),
            fds,
        })?;
        match beside {
            None => self.mux.add_block(block, window, size)?,
            Some((target, side)) => self.mux.split_block(block, target, side, size)?,
        }
        if launch.own {
            in_step("own", self.mux.own(client, block, launch.input));
        }
        let mut grid = crate::checkpoint::grid(size);
        grid.set_scrollback_max(self.config.controls.scrollback_lines());
        let (grid, parser) = fresh_screen(grid, self.config.grapheme_clustering);
        let mut rt = rt.screened(shared, grid, parser);
        rt.hold = launch.hold;
        rt.launched = true;
        rt.custom = launch.env.is_some() || launch.fds > 0 || launch.own;
        rt.agent = launch.agent.clone();
        rt.key = launch.key.clone();
        self.adopt(block, rt);
        Ok(Outcome::Done(Some(block.uuid())))
    }

    /// The held workspace of `source` and its last known directory, for a
    /// launch that starts there (D378). As `terminal.workspace-list`: the
    /// input lease on `source`, and a root that is known. Refused on an
    /// agent's block, whose jail does not hold the server (D372).
    fn workspace_of(
        &self,
        client: ClientId,
        source: BlockId,
    ) -> Result<(listing::Workspace, String), Refusal> {
        self.mux
            .authorize_input(client, source)
            .map_err(Refusal::from)?;
        let rt = self
            .blocks
            .get(&source)
            .ok_or(rusty_mux_core::Error::UnknownBlock(source))?;
        rt.refuse_agent("a launch in a block's workspace")?;
        let workspace = rt
            .started
            .workspace()
            .ok_or("the workspace root is unknown after a server restart")?;
        Ok((workspace.clone(), rt.started.cwd.clone()))
    }

    /// Holds `rt` as `block`'s, spooling the history its grid evicts
    /// while the server keeps state (C70).
    fn adopt(&mut self, block: BlockId, mut rt: BlockRt) {
        match &self.store {
            Some(store) => rt.keep_history(block, store.spool(block)),
            None => rt.stop_history(),
        }
        self.hold(block, rt);
    }

    /// Holds `rt` as `block`'s, the newest block for the image budget.
    fn hold(&mut self, block: BlockId, mut rt: BlockRt) {
        rt.born = self.next_born;
        self.next_born += 1;
        self.blocks.insert(block, rt);
    }

    /// Starts `start.block`'s program, for the caller to give a screen
    /// ([`Unscreened::screened`]) once the model holds the block.
    fn start(&mut self, start: Start<'_>) -> Result<Unscreened, Refusal> {
        let Start {
            block,
            session,
            window,
            size,
            config,
            started,
            owned,
            env,
            fds,
        } = start;
        let block_env = self.block_env(session, window, block);
        let env = match env {
            Some(exact) => pty::Env::Exact(exact),
            None => pty::Env::Server(&block_env),
        };
        let (pty, process) = pty::spawn(config, size, env, owned, fds)
            .map_err(|e| format!("spawning the block's program: {e}"))?;
        self.hosts.track(&process);
        let pty = Rc::new(pty);
        // Named after the program as started, so a block does not announce
        // its own program once it has exec'd.
        let foreground = process.pid().map(|pid| process::Foreground {
            pid,
            name: process::started_name(pid, &config.program),
        });
        let echo = pty.echo();
        Ok(Unscreened {
            block,
            pty,
            process,
            foreground,
            echo,
            started,
        })
    }

    /// `terminal.rerun` (D338): starts again the command a held block (not yet
    /// a restored one) was started with, in the block, under the lease. The screen
    /// stays and a line says when. Never done on its own (D72), and not for
    /// a block launched with its own environment, descriptors or owner.
    fn rerun(
        &mut self,
        shared: &Shared,
        client: ClientId,
        block: BlockId,
        args: &[(String, Value)],
    ) -> Result<Outcome, Refusal> {
        const METHOD: &str = "terminal.rerun";
        // `resume` (D332) is for an agent's block alone; see below.
        let resume = match args {
            [] => None,
            [(name, Value::Flag(resume))] if name == "resume" => Some(*resume),
            _ => return Err(format!("{METHOD} takes no arguments but resume").into()),
        };
        if self.stopping {
            return Err(String::from("the server is stopping").into());
        }
        self.mux
            .authorize_input(client, block)
            .map_err(Refusal::from)?;
        let rt = self
            .blocks
            .get(&block)
            .ok_or(rusty_mux_core::Error::UnknownBlock(block))?;
        if rt.released {
            return Err(format!("{METHOD}: the block's program was released to its owner").into());
        }
        if rt.live.is_some() {
            return Err(format!("{METHOD}: the block's program is still running").into());
        }
        if let Some(id) = &rt.replay {
            return Err(format!(
                "{METHOD}: the block replays archive record {id} and has no program to run again"
            )
            .into());
        }
        // A restored block does not say who launched it, so an agent's
        // cannot be told from a command's: refused until provenance is kept.
        if !rt.launched {
            return Err(format!(
                "{METHOD}: the block was restored after a restart, and what launched it \
                 is not known"
            )
            .into());
        }
        // Not the last run's reaping, nor its exit still to be announced:
        // a late one would read as the new run's.
        if !rt.finished {
            return Err(format!("{METHOD}: the block's last run has not finished ending").into());
        }
        // Not on the launcher's word: what the launch passed is what decides.
        // Its tokens are scoped and short-lived, so the program is never
        // replayed: the owner is asked to run it again through its profile.
        if rt.custom || rt.agent.is_some() {
            return self.relay_rerun(client, block, resume.unwrap_or(false));
        }
        if resume.is_some() {
            return Err(format!("{METHOD} takes no arguments").into());
        }
        let target = self
            .mux
            .block(block)
            .ok_or(rusty_mux_core::Error::UnknownBlock(block))?;
        let (window, size, owned) = (target.window(), target.size(), target.owner().is_some());
        let session = self
            .mux
            .window(window)
            .ok_or(rusty_mux_core::Error::UnknownWindow(window))?
            .session();
        // What it was started as, even a default shell: a config reloaded
        // since would otherwise start something else. It starts where its
        // shell last reported being (OSC 7, D375) while that is still a
        // local directory; else in the directory it was launched in, the
        // one the workspace explorer shows (D337): the held descriptor when
        // there is one, which survives a rename of the path, else the
        // launch path, which must still be a directory.
        let reported = terminal::reported_dir(&rt.grid);
        let held = rt
            .started
            .workspace
            .spawn_cwd()
            .filter(|_| reported.is_none());
        let launch = Launch {
            program: Some(Program {
                command: rt.started.program.clone(),
                args: rt.started.args.clone(),
            }),
            cwd: reported
                .map(|d| d.to_string_lossy().into_owned())
                .or_else(|| {
                    Some(rt.started.cwd.clone()).filter(|d| held.is_none() && !d.is_empty())
                }),
            ..Launch::default()
        };
        let mut config = launched(&self.config, &launch)?;
        if let Some(held) = held {
            config.cwd = held.into();
        }
        let started = Started {
            read_only: false,
            ..rt.started.clone()
        };
        let program = self.start(Start {
            block,
            session,
            window,
            size,
            config: &config,
            started,
            owned,
            env: None,
            fds: Vec::new(),
        })?;
        // CAN first, so a sequence the old program left unfinished ends.
        let mark = format!("\x18\r\n\x1b[2m-- re-run at {} --\x1b[0m\r\n", utc_clock());
        self.inject(block, mark.as_bytes());
        if let Some(rt) = self.blocks.get_mut(&block) {
            program.revive(shared, rt);
        }
        Ok(Outcome::Done(None))
    }

    /// Passes a re-run of an agent's block on (D338, card #1635): one
    /// [`Message::RerunRequested`], to its owner, or, for an agent's block
    /// with no owner that handles it, to the supervisor (D399).
    /// Done once that one has been told, which starts nothing: the orchestrator
    /// checks, mints fresh credentials and launches a new block. Refused
    /// while no one can be told.
    fn relay_rerun(
        &mut self,
        client: ClientId,
        block: BlockId,
        resume: bool,
    ) -> Result<Outcome, Refusal> {
        const HOW: &str = "re-run: an agent's block is re-run by its orchestrator through the \
                           agent's profile; start the run again from its card";
        let owner = self
            .mux
            .block(block)
            .and_then(|b| b.owner()?.client())
            .filter(|o| self.has(*o, Features::RERUN_REQUESTS));
        // Only an agent's block has a card a supervisor can run again (D399).
        let agent = self.blocks.get(&block).is_some_and(|rt| rt.agent.is_some());
        let (to, who) = match owner {
            Some(o) => (o, "owner"),
            None => (
                self.rerun_supervisor()
                    .filter(|_| agent)
                    .ok_or_else(|| Refusal::from(HOW.to_string()))?,
                "supervisor",
            ),
        };
        // Gone (in its takeover grace) or too far behind: not told, so not Done.
        if !self
            .clients
            .get(&to)
            .is_some_and(|out| out.queued() <= INPUT_REPORT_LIMIT)
        {
            return Err(
                format!("owner_unreachable: block {block}'s {who} can't be asked now").into(),
            );
        }
        let principal = self
            .mux
            .client(client)
            .ok_or(Error::UnknownClient(client))?
            .principal()
            .clone();
        let card = self
            .blocks
            .get(&block)
            .and_then(|rt| rt.agent.as_ref())
            .map(|a| a.card.clone())
            .unwrap_or_default();
        self.send(
            to,
            &Message::RerunRequested {
                block,
                client,
                principal,
                resume,
                card,
            },
        );
        self.flush();
        Ok(Outcome::Done(None))
    }

    /// The connection that supervises re-runs: one of the server's own
    /// account that negotiated both re-run features. The one chosen stays
    /// chosen while it qualifies, so a supervisor that connects later never
    /// takes over while the first still runs a command; when it goes, the
    /// lowest id of those left takes its place.
    fn rerun_supervisor(&mut self) -> Option<ClientId> {
        let fit = |s: &Self, c: ClientId| {
            let both = Features::RERUN_REQUESTS.union(Features::RERUN_SUPERVISOR);
            s.account.as_ref().is_some_and(|account| {
                s.clients.contains_key(&c)
                    && s.has(c, both)
                    && s.mux
                        .client(c)
                        .is_some_and(|k| k.principal().id() == account.id())
            })
        };
        let kept = self.rerun_supervisor.filter(|c| fit(self, *c));
        let chosen = kept.or_else(|| {
            let mut fits: Vec<ClientId> = self
                .clients
                .keys()
                .copied()
                .filter(|c| fit(self, *c))
                .collect();
            fits.sort_by_key(|c| c.uuid());
            fits.first().copied()
        });
        self.rerun_supervisor = chosen;
        chosen
    }

    /// `archive-block` (C84): saves a block whose program is gone, then
    /// closes it, for whoever may close it. The record is written first, so
    /// a failed write leaves the block as it was.
    fn archive_block(
        &mut self,
        client: ClientId,
        block: BlockId,
        card: Option<String>,
        label: Option<String>,
        why: Option<String>,
    ) -> Result<Outcome, Refusal> {
        let (card, label, why) = (
            card.unwrap_or_default(),
            label.unwrap_or_default(),
            why.unwrap_or_default(),
        );
        for (name, text) in [("card", &card), ("label", &label), ("why", &why)] {
            archive::check_text(name, text).map_err(|e| format!("archive-block: {e}"))?;
        }
        let state = self
            .store
            .as_ref()
            .map(|store| store.dir().to_path_buf())
            .ok_or("archive-block: this server keeps no state directory")?;
        self.mux
            .authorize_close(client, block)
            .map_err(Refusal::from)?;
        self.blocks
            .get_mut(&block)
            .ok_or(rusty_mux_core::Error::UnknownBlock(block))?
            .rouse()
            .map_err(Refusal::from)?;
        let rt = &self.blocks[&block];
        if rt.live.is_some() || rt.plugin.is_some() || rt.released || rt.reaping {
            return Err("archive-block: the block's program is still running".into());
        }
        if let Some(id) = &rt.replay {
            return Err(
                format!("archive-block: the block replays record {id}, already archived").into(),
            );
        }
        let transcript = transcript(rt)?;
        let by = self
            .mux
            .client(client)
            .map_or_else(String::new, |c| c.principal().id().to_owned());
        let when = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let id = format!(
            "{when:012}-{}",
            block.to_string().get(..8).unwrap_or_default()
        );
        let exit = match rt.exit {
            Some(ExitStatus::Code(n)) => format!("code:{n}"),
            Some(ExitStatus::Signal(n)) => format!("signal:{n}"),
            None => "unknown".to_owned(),
        };
        let record = archive::Record {
            id: &id,
            when,
            exit: &exit,
            card: &card,
            label: &label,
            why: &why,
            by: &by,
            block: &block.to_string(),
            program: &one_line(&rt.started.program)
                .chars()
                .take(256)
                .collect::<String>(),
            sensitive: archive::sensitive(&transcript),
        };
        archive::write(&state, &record, &transcript)
            .map_err(|e| format!("archive-block: writing the record: {e}"))?;
        self.mux.close_block(block).map_err(Refusal::from)?;
        Ok(Outcome::Done(None))
    }

    /// The state directory, for a client that may read the archive: the
    /// server's own account, or any client of a server one account uses.
    fn archive_dir(&self, client: ClientId, what: &str) -> Result<PathBuf, Refusal> {
        let asker = self.mux.client(client).ok_or("unknown client")?.principal();
        if self.account.as_ref().is_some_and(|a| a.id() != asker.id()) {
            return Err(
                format!("{what}: only the server's own account may read the archive").into(),
            );
        }
        let store = self
            .store
            .as_ref()
            .ok_or_else(|| format!("{what}: this server keeps no state directory"))?;
        Ok(store.dir().to_path_buf())
    }

    fn archive_list(
        &self,
        client: ClientId,
        req: u64,
        card: Option<String>,
        before: Option<String>,
    ) -> Result<Outcome, Refusal> {
        let dir = self.archive_dir(client, "archive-list")?;
        let rated = self.has(client, Features::ARCHIVE_LABEL);
        let text = archive::list(&dir, card.as_deref(), before.as_deref(), rated)
            .map_err(|e| format!("archive-list: reading the archive: {e}"))?;
        reply("archive-list", &[Message::Text { req, text }])
    }

    fn archive_show(&self, client: ClientId, req: u64, id: String) -> Result<Outcome, Refusal> {
        let dir = self.archive_dir(client, "archive-show")?;
        let rated = self.has(client, Features::ARCHIVE_LABEL);
        let text = archive::show(&dir, &id, rated).map_err(|e| match e.kind() {
            io::ErrorKind::NotFound => format!("archive-show: no record {id}"),
            _ => format!("archive-show: reading the record: {e}"),
        })?;
        reply("archive-show", &[Message::Text { req, text }])
    }

    /// `archive-label` (rusty_term D451): rate record `id` `good` or `bad`,
    /// or clear it with `none` or no rating. Access as `archive-show`; a
    /// sensitive record may be rated, since a rating is metadata (D339).
    fn archive_label(
        &self,
        client: ClientId,
        id: &str,
        rating: Option<&str>,
    ) -> Result<Outcome, Refusal> {
        let dir = self.archive_dir(client, "archive-label")?;
        archive::rate(&dir, id, rating.unwrap_or("none")).map_err(|e| match e.kind() {
            io::ErrorKind::NotFound => format!("archive-label: no record {id}"),
            io::ErrorKind::InvalidInput => format!("archive-label: {e}"),
            _ => format!("archive-label: writing the rating: {e}"),
        })?;
        Ok(Outcome::Done(None))
    }

    /// `archive-replay` (C84 slice 2): record `id` reopened as a new held
    /// block of `window` with no program, its transcript as screen and
    /// scrollback. No spool: the record is its history. A `sensitive`
    /// record is refused on a server other accounts share, whose guests a
    /// share could show the block to, now or later (Nano, D391).
    fn archive_replay(
        &mut self,
        client: ClientId,
        window: WindowId,
        size: Size,
        id: &str,
    ) -> Result<Outcome, Refusal> {
        const WHAT: &str = "archive-replay";
        if self.stopping {
            return Err(String::from("the server is stopping").into());
        }
        validate_size(size)?;
        let dir = self.archive_dir(client, WHAT)?;
        let session = self
            .mux
            .window(window)
            .ok_or(rusty_mux_core::Error::UnknownWindow(window))?
            .session();
        // A replay holds a block like any other (C23).
        self.check_block_limit(client, session)?;
        let record = archive::show(&dir, id, false).map_err(|e| match e.kind() {
            io::ErrorKind::NotFound => format!("{WHAT}: no record {id}"),
            _ => format!("{WHAT}: reading the record: {e}"),
        })?;
        let (header, transcript) =
            archive::split(&record).ok_or_else(|| format!("{WHAT}: record {id} is damaged"))?;
        if archive::is_sensitive(header) && self.mux.is_shared() {
            return Err(format!(
                "{WHAT}: record {id} is marked sensitive and this server is shared with other accounts"
            )
            .into());
        }
        let (grid, parser) = fresh_screen(
            crate::checkpoint::grid(size),
            self.config.grapheme_clustering,
        );
        let started = Started {
            shell: false,
            read_only: true,
            program: REPLAY_PROGRAM.to_owned(),
            args: vec![id.to_owned()],
            cwd: String::new(),
            workspace: listing::Workspace::default(),
        };
        let mut rt = BlockRt::read_only(grid, parser, started);
        rt.parser
            .advance(&mut rt.grid, &archive::screen_bytes(transcript));
        drop(rt.parser.take_responses());
        rt.stop_history();
        rt.hold = true;
        rt.replay = Some(id.to_owned());
        let block = BlockId::from_uuid(Uuid::new_v4());
        self.mux.add_block(block, window, size)?;
        self.hold(block, rt);
        in_step(
            "replay name",
            self.mux
                .rename(EntityId::Block(block), format!("replay {id}")),
        );
        Ok(Outcome::Done(Some(block.uuid())))
    }

    /// A block of the plugin type `ty` (C66): no PTY and no program of the
    /// client's naming. The plugin the owner configured draws its screen, and
    /// starts on a thread of its own, so a slow start never holds the server;
    /// a failure to start ends the block with the reason on its screen. Saved
    /// and restored read-only, like a block whose program ended.
    #[allow(clippy::too_many_arguments)]
    fn create_plugin_block(
        &mut self,
        shared: &Shared,
        client: ClientId,
        window: WindowId,
        size: Size,
        launch: &Launch,
        ty: &str,
        beside: Option<(BlockId, Side)>,
    ) -> Result<Outcome, Refusal> {
        let def = self
            .config
            .plugins
            .find(ty)
            .ok_or_else(|| format!("bad_launch(type): no plugin serves the type `{ty}`"))?
            .clone();
        let block = BlockId::from_uuid(Uuid::new_v4());
        let (notes, inbox) = rusty_tokio::sync::mpsc::unbounded_channel();
        let running = plugin::Running::start(&def, size.cols(), size.rows(), launch.own, notes)
            .map_err(|e| format!("starting the plugin `{ty}`: {e}"))?;
        match beside {
            None => self.mux.add_block(block, window, size)?,
            Some((target, side)) => self.mux.split_block(block, target, side, size)?,
        }
        if launch.own {
            in_step("own", self.mux.own(client, block, launch.input));
        }
        let mut grid = crate::checkpoint::grid(size);
        grid.set_scrollback_max(self.config.controls.scrollback_lines());
        let (grid, parser) = fresh_screen(grid, self.config.grapheme_clustering);
        let started = Started {
            shell: false,
            read_only: true,
            program: format!("{PLUGIN_PROGRAM}{ty}"),
            args: Vec::new(),
            cwd: String::new(),
            workspace: listing::Workspace::default(),
        };
        let mut rt = BlockRt::read_only(grid, parser, started);
        rt.hold = launch.hold;
        rt.custom = launch.own;
        rt.agent = launch.agent.clone();
        rt.key = launch.key.clone();
        rt.plugin = Some(running);
        self.adopt(block, rt);
        self.audit(
            "plugin-start",
            &[("block", &block), ("type", &ty), ("client", &client)],
        );
        rusty_tokio::task::spawn_local(plugin_pump(shared.clone(), block, ty.to_owned(), inbox));
        Ok(Outcome::Done(Some(block.uuid())))
    }

    /// `TYPE.verb` on a plugin's block (C66): the plugin's own catalog entry,
    /// checked by the plugin's Describe, not by the static catalog. It acts
    /// for the lease holder, like typing does, and runs off the server's
    /// thread, because the plugin answers when it likes.
    fn plugin_call(
        &mut self,
        client: ClientId,
        block: BlockId,
        (full, known): (&str, bool),
        bare: String,
        caller: plugin::Caller,
        args: Vec<(String, Value)>,
    ) -> Result<Outcome, Refusal> {
        self.require(
            client,
            Features::BLOCK_CALL.union(Features::BLOCK_PLUGINS),
            full,
        )?;
        self.mux
            .authorize_input(client, block)
            .map_err(Refusal::from)?;
        if caller.full() {
            let max = plugin::MAX_OPEN_CALLS as u64;
            let limit = crate::controls::Limit {
                what: "plugin-calls",
                max,
            };
            return Err(self.limited(client, limit));
        }
        // Only a method the plugin described is named: any other is what the
        // client typed, which may be a secret.
        let logged = if known { full } else { "-" };
        self.audit(
            "plugin-call",
            &[("block", &block), ("method", &logged), ("client", &client)],
        );
        let text = args
            .into_iter()
            .map(|(name, value)| Ok((name, plugin_arg(value).map_err(|e| format!("{full}: {e}"))?)))
            .collect::<Result<Vec<_>, String>>()?;
        Ok(Outcome::Blocking {
            method: "plugin.call",
            work: Box::new(move || caller.call(&bare, text)),
        })
    }

    /// A plugin raised `name`: told to the clients that asked for plugin
    /// events (C66).
    fn plugin_event(&mut self, block: BlockId, name: String, value: String) {
        in_step(
            "plugin event",
            self.mux.note_plugin_event(block, name, value),
        );
        self.flush();
    }

    /// What a plugin described, for [`plugin::Running::describes`].
    fn plugin_methods(&mut self, block: BlockId, methods: Vec<String>) {
        if let Some(plugin) = self
            .blocks
            .get_mut(&block)
            .and_then(|rt| rt.plugin.as_mut())
        {
            plugin.set_methods(methods);
        }
    }

    /// A plugin's block ended, by its own exit or a failure: a held block
    /// stays, read-only, with its screen (C78); another is closed.
    fn plugin_ended(&mut self, block: BlockId) {
        let Some(rt) = self.blocks.get_mut(&block) else {
            return;
        };
        if rt.plugin.take().is_none() {
            return;
        }
        rt.unsaved = true;
        self.exited(block, None);
    }

    /// Where a block's program is, for `rusty-mux-ctl` run inside it.
    fn block_env(
        &self,
        session: rusty_mux_core::SessionId,
        window: WindowId,
        block: BlockId,
    ) -> Vec<(&'static str, OsString)> {
        let mut env = vec![
            ("RUSTY_MUX_SESSION", session.to_string().into()),
            ("RUSTY_MUX_WINDOW", window.to_string().into()),
            ("RUSTY_MUX_BLOCK", block.to_string().into()),
        ];
        if let Some(socket) = &self.socket {
            env.push(("RUSTY_MUX_SOCKET", socket.clone().into_os_string()));
        }
        env
    }

    /// Input for the PTY, after announcing an echo mode change, which then
    /// precedes anything the input makes the program print.
    fn input(
        &mut self,
        client: ClientId,
        req: u64,
        block: BlockId,
        data: Vec<u8>,
    ) -> Result<Outcome, Refusal> {
        self.mux
            .authorize_input(client, block)
            .map_err(Refusal::from)?;
        let rt = self
            .blocks
            .get_mut(&block)
            .ok_or_else(|| format!("block {block} has no PTY"))?;
        rt.touch();
        if let Some(plugin) = &rt.plugin {
            plugin.input(data);
            return Ok(Outcome::Done(None));
        }
        let live = rt.live()?;
        let (pty, revoke) = (live.pty.clone(), live.revoke.clone());
        let report = self.reporting(client, block)?;
        self.check_input_rate(client, data.len())?;
        self.check_echo(block);
        let key = self.echoes(client).then_some((block, req));
        Ok(Outcome::Write(PtyWrite {
            pty,
            revoke,
            data,
            key,
            report,
        }))
    }

    /// For input `client` may write to `block`: what to report it as, on an
    /// owner-only block, or a refusal when the owner can't be told now,
    /// being in its reconnect grace or behind on its output (C77). Input is
    /// never delivered without being reported.
    fn reporting(
        &self,
        client: ClientId,
        block: BlockId,
    ) -> Result<Option<(BlockId, ClientId)>, Refusal> {
        let Some(target) = self.mux.block(block) else {
            return Ok(None);
        };
        if target.input() != InputMode::OwnerOnly {
            return Ok(None);
        }
        let owner = target.owner().and_then(|o| o.client());
        let reachable = owner
            .and_then(|o| self.clients.get(&o))
            .is_some_and(|out| out.queued() <= INPUT_REPORT_LIMIT);
        if !reachable {
            return Err(format!(
                "input_unrecorded: block {block}'s owner can't be told of input now"
            )
            .into());
        }
        Ok(Some((block, client)))
    }

    /// `shutdown` (C36b): starts the clean stop for a client of the server's
    /// own account. A stop ends every session, so no lesser owner may ask.
    fn shutdown(&mut self, client: ClientId) -> Result<Outcome, Refusal> {
        let asker = self.mux.client(client).ok_or("unknown client")?.principal();
        let Some(account) = self.account.as_ref().filter(|_| self.shutdown.is_some()) else {
            return Err(
                "this server is not stopped by request; it is stopping already, or \
                        its owner stops it"
                    .into(),
            );
        };
        if asker.id() != account.id() {
            return Err(format!("only {} may stop this server", account.id()).into());
        }
        if let Some(stop) = self.shutdown.take() {
            // The receiver is serve_for's; gone only once it has stopped.
            let _ = stop.send(());
        }
        Ok(Outcome::Done(None))
    }

    /// Tells `block`'s owner that `client` asks for its lease (Q26): one
    /// [`Message::LeaseRequested`], to the owner only; for an open block on
    /// a shared server, to the clients of the principal that may grant it
    /// (the creator's). The one asked decides.
    fn request_lease(&mut self, client: ClientId, block: BlockId) -> Result<Outcome, Refusal> {
        let target = self.mux.block(block).ok_or(Error::UnknownBlock(block))?;
        let owned = target.input() == InputMode::OwnerOnly;
        let askees = self.mux.lease_askees(block)?;
        if askees.is_empty() && !owned && self.mux.is_shared() {
            return Err(
                format!("owner_unreachable: block {block}'s creator can't be asked now").into(),
            );
        }
        if askees.is_empty() {
            return Err(format!("block {block} takes input from anyone: acquire its lease").into());
        }
        if askees.contains(&client) {
            return Err(format!("block {block} is yours: acquire its lease").into());
        }
        // As C77's input reports: one behind on its output isn't sent
        // more, so a flood of asks can't push it over its budget.
        let askees: Vec<ClientId> = askees
            .into_iter()
            .filter(|a| {
                self.has(*a, Features::LEASE_REQUESTS)
                    && self
                        .clients
                        .get(a)
                        .is_some_and(|out| out.queued() <= INPUT_REPORT_LIMIT)
            })
            .collect();
        if askees.is_empty() {
            let who = if owned { "owner" } else { "creator" };
            return Err(
                format!("owner_unreachable: block {block}'s {who} can't be asked now").into(),
            );
        }
        let principal = self
            .mux
            .client(client)
            .ok_or(Error::UnknownClient(client))?
            .principal()
            .clone();
        let ask = Message::LeaseRequested {
            block,
            client,
            principal,
        };
        for askee in askees {
            self.send(askee, &ask);
        }
        self.flush();
        Ok(Outcome::Done(None))
    }

    /// Tells `block`'s owner of `data`, which `from` just wrote to its
    /// program (C77): one [`Message::InputBatch`], numbered per block.
    pub(crate) fn report_input(&mut self, block: BlockId, from: ClientId, data: Vec<u8>) {
        let Some(owner) = self.mux.block(block).and_then(|b| b.owner()?.client()) else {
            return;
        };
        let Some(rt) = self.blocks.get_mut(&block) else {
            return;
        };
        rt.input_seq += 1;
        let batch = Message::InputBatch {
            block,
            client: from,
            seq: rt.input_seq,
            data,
        };
        self.send(owner, &batch);
        self.flush();
    }

    /// Whether `client` negotiated [`Features::ECHO_ACK`].
    fn echoes(&self, client: ClientId) -> bool {
        self.features
            .get(&client)
            .is_some_and(|f| f.contains(Features::ECHO_ACK))
    }

    /// `client`'s input `req` to `block`, sent on the connection owning
    /// `cancel`, was written at `at`: its ack is due a grace later, at a
    /// drain or from the reader's timer. Not if another connection took
    /// the client over while the write was under way: request numbers
    /// start afresh there, so the ack would claim a request it never sent.
    pub(crate) fn written(
        &mut self,
        client: ClientId,
        cancel: &Rc<Notify>,
        (block, req): (BlockId, u64),
        at: Instant,
    ) {
        if !self.served_by(client, cancel) {
            return;
        }
        let Some(rt) = self.blocks.get_mut(&block) else {
            return;
        };
        // No reader drains a released block: its keys were resolved by
        // the release's `EchoMode` instead (`end_echo`).
        let Some(live) = &rt.live else {
            return;
        };
        live.wake.notify_one();
        rt.waiting.written(client, req, at);
    }

    /// `block`'s output has ended for good (C76 release): nothing will be
    /// read again, so no key can be acked under [`Message::EchoAck`]'s
    /// contract. Drops its keys and says the echo is now
    /// [`Echo::Unknown`], which tells
    /// every client to stop predicting and drop its guesses: the terminal
    /// resolution of every pending key, the one written after this too.
    #[cfg(target_os = "linux")]
    fn end_echo(&mut self, block: BlockId) {
        let Some(rt) = self.blocks.get_mut(&block) else {
            return;
        };
        rt.waiting = Waiting::default();
        if std::mem::replace(&mut rt.echo, Echo::Unknown) == Echo::Unknown {
            return;
        }
        for client in self.attached(block) {
            self.send_echo(client, block);
        }
    }

    /// When the reader should next drain `block` for an ack.
    fn echo_due(&self, block: BlockId) -> Option<Instant> {
        self.blocks.get(&block)?.waiting.due()
    }

    /// A read of `block` at `at` found nothing: acks the keys whose grace
    /// ended by then, after every Output frame read before it.
    fn drained(&mut self, block: BlockId, at: Instant) {
        self.check_echo(block);
        let Some(rt) = self.blocks.get_mut(&block) else {
            return;
        };
        for (client, req) in rt.waiting.drained(at) {
            self.send(client, &Message::EchoAck { block, req });
        }
    }

    /// Reads who echoes on `block`'s terminal and, if that changed, tells
    /// every attached client with [`Features::ECHO_ACK`]. Whether it changed.
    fn check_echo(&mut self, block: BlockId) -> bool {
        let Some(rt) = self.blocks.get_mut(&block) else {
            return false;
        };
        let Some(live) = &rt.live else {
            return false;
        };
        let mode = live.pty.echo();
        if std::mem::replace(&mut rt.echo, mode) == mode {
            return false;
        }
        for client in self.attached(block) {
            self.send_echo(client, block);
        }
        true
    }

    /// Tells `client`, if it negotiated [`Features::ECHO_ACK`], who echoes
    /// on `block`'s terminal.
    fn send_echo(&mut self, client: ClientId, block: BlockId) {
        let Some(rt) = self.blocks.get(&block) else {
            return;
        };
        let mode = rt.echo;
        if self.echoes(client) {
            self.send(client, &Message::EchoMode { block, mode });
        }
    }

    /// Drops `client`'s keys on every block.
    fn forget_keys(&mut self, client: ClientId) {
        self.blocks
            .values_mut()
            .for_each(|rt| rt.waiting.forget(client));
    }

    /// The clients attached to `block`.
    fn attached(&self, block: BlockId) -> Vec<ClientId> {
        self.clients
            .keys()
            .copied()
            .filter(|&c| self.mux.client(c).and_then(|c| c.attached()) == Some(block))
            .collect()
    }

    fn resize(&mut self, client: ClientId, block: BlockId, size: Size) -> Result<Outcome, Refusal> {
        validate_size(size)?;
        self.mux
            .authorize_input(client, block)
            .map_err(Refusal::from)?;
        let rt = self
            .blocks
            .get_mut(&block)
            .ok_or_else(|| format!("block {block} has no PTY"))?;
        // Wake first: a failed wake must leave every geometry unchanged.
        rt.rouse()?;
        if let Some(plugin) = &rt.plugin {
            plugin.resize(size.cols(), size.rows());
        }
        // A read-only block's grid resizes alone.
        if let Some(live) = &rt.live {
            live.pty
                .resize(size)
                .map_err(|e| format!("resizing the PTY: {e}"))?;
        }
        self.mux
            .resize_block(client, block, size)
            .map_err(Refusal::from)?;
        rt.grid.resize(size.cols().into(), size.rows().into());
        rt.unsaved = true;
        Ok(Outcome::Done(None))
    }

    /// Applies an agent hook's report (`terminal.report-status`) to
    /// `block`'s status and announces what that changed in what is shown.
    fn report_status(
        &mut self,
        block: BlockId,
        named: &[(&str, Value)],
    ) -> Result<Outcome, Refusal> {
        let text = |name: &str| {
            named.iter().find_map(|(n, v)| match v {
                Value::Text(t) if *n == name => Some(t.as_str()),
                _ => None,
            })
        };
        let parts = Parts {
            id: text("id"),
            state: text("state").unwrap_or_default(),
            kind: text("kind"),
            app: text("app"),
            msg: text("msg"),
        };
        let report = parts
            .report()
            .ok_or("terminal.report-status: the fields are not a valid OSC 7501 report")?;
        let rt = self
            .blocks
            .get_mut(&block)
            .ok_or(rusty_mux_core::Error::UnknownBlock(block))?;
        let before = rt.status.shown().states();
        rt.status.hook(report, Instant::now());
        let status = terminal::absorbed(&before, &rt.status.shown().states());
        announce_status(&mut self.mux, block, status);
        Ok(Outcome::Done(None))
    }

    /// Feeds PTY output to the block's grid and tees it to attached clients.
    /// Returns the terminal's replies to queries, for the PTY.
    fn output(&mut self, block: BlockId, data: &[u8]) -> Vec<u8> {
        // A watcher's time may be up with no request of its own to say so:
        // it sees nothing more of the screen (C14).
        self.mux.expire_grants(now_ms());
        // A mode change, such as echo turned off before a password prompt,
        // goes ahead of the output printed after it.
        self.check_echo(block);
        let attached = self.attached(block);
        let (lazy, plain): (Vec<ClientId>, Vec<ClientId>) = attached
            .into_iter()
            .partition(|c| self.lazy_images.contains(c));
        let Some(rt) = self.blocks.get_mut(&block) else {
            return Vec::new();
        };
        if let Err(e) = rt.rouse() {
            eprintln!("rusty-mux-server: block {block}: {e}; its output is dropped");
            return Vec::new();
        }
        let stamp = rt.grid.image_stamp();
        // A pixel-free client is sent the output with Kitty payloads cut out
        // and what each command left in the store told after it.
        let lazy_data = if LAZY_IMAGES_GRANTED {
            rt.lazy
                .feed(&mut rt.grid, &mut rt.parser, data, !lazy.is_empty())
        } else {
            rt.parser.advance(&mut rt.grid, data);
            None
        };
        let images_changed = rt.grid.image_stamp() != stamp;
        rt.spill(block);
        rt.unsaved = true;
        let replies = rt.parser.take_responses();
        let status = terminal::absorb_status(&mut rt.grid, &mut rt.status, Instant::now());
        announce_status(&mut self.mux, block, status);
        let (pwd, title) = rt.seen.changes(&rt.grid);
        if pwd {
            in_step("pwd", self.mux.note_pwd(block));
        }
        if title {
            in_step("title", self.mux.note_title(block));
        }
        if std::mem::take(&mut rt.grid.bell) {
            in_step("bell", self.mux.note_bell(block));
        }
        if let Some(progress) = rt.seen.progress(&rt.grid) {
            in_step("progress", self.mux.note_progress(block, progress));
        }
        for (title, body) in rt.grid.notifications.drain(..) {
            in_step(
                "notification",
                self.mux.note_notification(block, title, body),
            );
        }
        for selection in terminal::take_clipboard(&mut rt.grid) {
            in_step("clipboard", self.mux.note_clipboard(block, selection));
        }
        let reads = terminal::take_clipboard_reads(&mut rt.grid);
        // What a terminal host would relay, such as the bell; clients
        // already have the raw output.
        rt.grid.take_host_out();
        self.check_process(block, false);
        let frame = encode(&Message::Output {
            block,
            data: data.to_vec(),
        });
        let lazy_frame = lazy_data
            .map(|data| encode(&Message::Output { block, data }))
            .transpose();
        match (frame, lazy_frame) {
            (Ok(frame), Ok(lazy_frame)) => {
                let lazy_frame = lazy_frame.unwrap_or_else(|| frame.clone());
                plain
                    .into_iter()
                    .for_each(|c| self.send_frame(c, frame.clone()));
                lazy.into_iter()
                    .for_each(|c| self.send_frame(c, lazy_frame.clone()));
            }
            (Err(err), _) | (_, Err(err)) => {
                eprintln!("rusty-mux-server: encoding output of block {block}: {err}")
            }
        }
        // After the output the images came with, so a client is not told to
        // drop an image before it hears of it.
        if images_changed {
            self.enforce_image_cap();
        }
        // After the output, so a holder has the bytes (an OSC 52 set before
        // the query) before it is asked.
        if !reads.is_empty() {
            self.ask_clipboard(block, reads);
        }
        self.flush();
        replies
    }

    /// Keeps the images of all blocks within [`IMAGE_CAP`], dropping the
    /// oldest block's oldest images first, and tells each pixel-free client
    /// of the block what went (D395).
    fn enforce_image_cap(&mut self) {
        let total = |blocks: &HashMap<BlockId, BlockRt>| -> usize {
            blocks.values().map(BlockRt::image_bytes).sum()
        };
        let mut over = total(&self.blocks).saturating_sub(self.image_cap);
        if over == 0 {
            return;
        }
        let mut touched = std::collections::BTreeSet::new();
        // A block that cannot be woken is left alone rather than retried.
        let mut stuck = std::collections::HashSet::new();
        while over > 0 {
            let Some((oldest, rt)) = self
                .blocks
                .iter_mut()
                .filter(|(id, rt)| rt.image_bytes() > 0 && !stuck.contains(*id))
                .min_by_key(|(_, rt)| rt.born)
                .map(|(&id, rt)| (id, rt))
            else {
                break;
            };
            if let Err(e) = rt.rouse() {
                eprintln!("rusty-mux-server: block {oldest}: {e}; its images stay");
                stuck.insert(oldest);
                continue;
            }
            let before = rt.grid.image_bytes();
            rt.grid.drop_oldest_image();
            over = over.saturating_sub(before - rt.grid.image_bytes());
            // A saved screen must forget them too.
            rt.unsaved = true;
            touched.insert(oldest);
        }
        for id in touched {
            self.tell_dropped(id);
        }
    }

    /// Tells `block`'s pixel-free clients which images the store dropped,
    /// if its parser is between sequences; else its next output does.
    fn tell_dropped(&mut self, block: BlockId) {
        let Some(rt) = self.blocks.get_mut(&block) else {
            return;
        };
        let deletes = rt.lazy.dropped(&rt.grid, &rt.parser);
        if deletes.is_empty() {
            return;
        }
        let Ok(frame) = encode(&Message::Output {
            block,
            data: deletes,
        }) else {
            return;
        };
        for c in self.attached(block) {
            if self.lazy_images.contains(&c) {
                self.send_frame(c, frame.clone());
            }
        }
    }

    /// Feeds `bytes` of the server's own to `block`'s terminal and to every
    /// client attached to it, as if its program had written them, so all
    /// copies of the terminal stay alike. They must ask nothing: the
    /// program would read an answer as input.
    fn inject(&mut self, block: BlockId, bytes: &[u8]) {
        let replies = self.output(block, bytes);
        if !replies.is_empty() {
            eprintln!(
                "rusty-mux-server: block {block} answered the server's own bytes; \
                 {} bytes of answer dropped",
                replies.len()
            );
        }
    }

    /// Announces the foreground process group of `block` if another took
    /// its terminal since the last check, or, on a `refresh`, if its
    /// program's name changed ([`process::Foreground::observe`]).
    fn check_process(&mut self, block: BlockId, refresh: bool) {
        let Some(rt) = self.blocks.get_mut(&block) else {
            return;
        };
        let foreground = rt.live.as_ref().and_then(|l| l.pty.foreground());
        let (Some(pid), Some(seen)) = (foreground, rt.foreground.as_mut()) else {
            return;
        };
        if !seen.observe(pid, refresh, process::lookup) {
            return;
        }
        let name = seen.name.clone();
        in_step("process", self.mux.note_process(block, pid, name));
    }

    /// [`Self::check_process`], names refreshed, and [`Self::check_echo`]
    /// for every block, then broadcasts.
    fn check_processes(&mut self) {
        self.mux.expire_grants(now_ms());
        let blocks: Vec<BlockId> = self.blocks.keys().copied().collect();
        let ports = self.ports_due();
        self.check_forwards();
        for block in blocks {
            self.check_process(block, true);
            self.check_echo(block);
            if ports {
                self.check_ports(block);
            }
        }
        self.flush();
    }

    /// Whether this poll reads the listening ports: every [`PORTS_EVERY`]th
    /// one, and only when a client could be told of a change.
    fn ports_due(&mut self) -> bool {
        self.ports_tick = (self.ports_tick + 1) % PORTS_EVERY;
        self.ports_tick == 0 && self.features.values().any(|f| f.contains(Features::PORTS))
    }

    /// Announces the block's listening ports if they differ from the last
    /// announcement.
    fn check_ports(&mut self, block: BlockId) {
        let Some(rt) = self.blocks.get_mut(&block) else {
            return;
        };
        let Some(pid) = rt.live.as_ref().and_then(|l| l.process.pid()) else {
            return;
        };
        let now = ports::text(&ports::listening(pid));
        if now == rt.ports {
            return;
        }
        rt.ports = now;
        in_step("ports", self.mux.note_ports(block));
    }

    /// The block's output ended: stop serving its PTY, without aborting the
    /// reader that is calling this. Its program, to reap; `None` if a
    /// client closed the block first. A held block stays, read-only, with
    /// its screen and scrollback (C78).
    fn hang_up(&mut self, block: BlockId) -> Option<Process> {
        if let Some(rt) = self.blocks.get_mut(&block)
            && rt.hold
        {
            let live = rt.live.take()?;
            // Saved and restored read-only from now on (D72).
            rt.started.read_only = true;
            rt.unsaved = true;
            live.pty.release();
            rt.reaping = true;
            return Some(live.process);
        }
        self.blocks.remove(&block).and_then(|rt| rt.release(false))
    }

    /// The block's program ended: announce how, if known, and close the
    /// block, unless a client closed it while the program was reaped or it
    /// is held (C78).
    fn exited(&mut self, block: BlockId, status: Option<ExitStatus>) {
        if let Some(rt) = self.blocks.get_mut(&block) {
            rt.finished = true;
        }
        if let Some(status) = status
            && self.mux.note_exit(block, status).is_err()
        {
            return;
        }
        if let Some(rt) = self.blocks.get_mut(&block) {
            rt.exit = status;
            rt.reaping = false;
        }
        let held = self.blocks.get(&block).is_some_and(|rt| rt.hold);
        if held {
            return self.flush();
        }
        if self.mux.close_block(block).is_ok() {
            self.flush();
        }
    }

    fn send_snapshot(&mut self, client: ClientId, block: BlockId) {
        let split = self.has(client, Features::BACKGROUND_HISTORY);
        // Placements ride only to a client that asked for them (C53 S2): a
        // reader without the trailing section rejects it.
        let images = self.has(client, Features::IMAGES);
        let Some(rt) = self.blocks.get_mut(&block) else {
            return;
        };
        if let Err(e) = rt.rouse() {
            eprintln!("rusty-mux-server: block {block}: {e}");
            self.drop_client(client);
            return;
        }
        // With C03 the checkpoint carries the screen only and the history
        // follows Ready, newest first.
        let lazy = images && self.lazy_images.contains(&client);
        if lazy {
            rt.lazy.attached(&rt.grid);
        }
        let encoded = match (split, images) {
            (true, true) if lazy => rusty_term_core::checkpoint::encode_split_lazy(
                &rt.grid,
                &rt.parser,
                crate::checkpoint::CHUNK_BYTES,
            ),
            (false, true) if lazy => rusty_term_core::checkpoint::encode_lazy(&rt.grid, &rt.parser)
                .map(|data| (data, Vec::new())),
            (true, true) => rusty_term_core::checkpoint::encode_split_with_images(
                &rt.grid,
                &rt.parser,
                crate::checkpoint::CHUNK_BYTES,
            ),
            (true, false) => rusty_term_core::checkpoint::encode_split(
                &rt.grid,
                &rt.parser,
                crate::checkpoint::CHUNK_BYTES,
            ),
            (false, true) => rusty_term_core::checkpoint::encode_with_images(&rt.grid, &rt.parser)
                .map(|data| (data, Vec::new())),
            (false, false) => rusty_term_core::checkpoint::encode(&rt.grid, &rt.parser)
                .map(|data| (data, Vec::new())),
        };
        let (data, history) = match encoded {
            Ok(encoded) => encoded,
            Err(err) => {
                eprintln!("rusty-mux-server: encoding checkpoint: {err}");
                self.drop_client(client);
                return;
            }
        };
        if !self
            .clients
            .get(&client)
            .is_some_and(|out| out.checkpoint(block, data, history))
        {
            self.drop_client(client);
        }
        // Waking a parked block can bring its images back over the budget.
        self.enforce_image_cap();
    }

    fn send(&mut self, client: ClientId, message: &Message) {
        match encode(message) {
            Ok(frame) => self.send_frame(client, frame),
            Err(err) => {
                eprintln!("rusty-mux-server: encoding a message for client {client}: {err}");
                self.drop_client(client);
            }
        }
    }

    /// Queues a frame; a client over budget is dropped.
    fn send_frame(&mut self, client: ClientId, frame: Vec<u8>) {
        let Some(outbox) = self.clients.get(&client) else {
            return;
        };
        if !outbox.push(frame) {
            if outbox.is_datagram() && self.tokens.contains_key(&client) {
                return self.go_stale(client);
            }
            eprintln!("rusty-mux-server: dropping client {client}: output queue over budget");
            self.drop_client(client);
        }
    }

    /// Announces the server's tailnet node in `state` (C27) to the clients
    /// that asked for it. Only the Linux shared server has a tailnet.
    #[cfg(target_os = "linux")]
    pub(crate) fn tailscale_status(&mut self, state: TailscaleState, node: Option<String>) {
        self.mux.note_tailscale_status(state, node);
        self.flush();
    }

    /// `terminal.upload`: one chunk of a file into `block`'s upload folder.
    fn upload(&self, block: BlockId, named: &[(&str, Value)]) -> Result<Blocking, Refusal> {
        let text = |param| {
            named.iter().find_map(|(n, v)| match v {
                Value::Text(t) if *n == param => Some(t.clone()),
                _ => None,
            })
        };
        let data = named.iter().find_map(|(n, v)| match v {
            Value::Bytes(b) if *n == "data" => Some(b.as_slice()),
            _ => None,
        });
        // Before a copy is made or a shared slot is taken.
        if data.is_some_and(|d| d.len() > upload::CHUNK_MAX) {
            return Err(format!(
                "terminal.upload: a chunk is at most {} bytes",
                upload::CHUNK_MAX
            )
            .into());
        }
        let data = data.map(<[u8]>::to_vec);
        let done = named
            .iter()
            .any(|(n, v)| *n == "done" && matches!(v, Value::Flag(true)));
        let (Some(name), Some(data)) = (text("name"), data) else {
            return Err("terminal.upload: missing name or data".to_owned().into());
        };
        let offset = u64::from(lines(named, "offset"));
        let store = self.store.clone().ok_or(
            "terminal.upload: the server keeps no state directory to put files in".to_owned(),
        )?;
        let slot = Arc::clone(self.uploads.borrow_mut().entry(block).or_default());
        let deadline = Instant::now() + listing::DEADLINE;
        // The disk work runs off the event loop, like a listing, and one
        // block's transfers take turns.
        Ok(Box::new(move || {
            let dir = store.upload_path(block);
            slot.run(&dir, deadline, || {
                let dir = store.upload_dir(block).map_err(|e| e.to_string())?;
                Ok(match upload::receive(&dir, &name, offset, &data, done)? {
                    upload::Received::Partial(n) => n.to_string(),
                    upload::Received::Done(path) => path.display().to_string(),
                })
            })
        }))
    }

    /// Deletes closed `block`'s spool by its path, whether or not a handle
    /// to it is left. A stopping server closes no block, so keeps them all.
    fn forget_history(&self, block: BlockId) {
        if let Some(Err(e)) = self.store.as_ref().map(|s| s.remove_spool(block)) {
            eprintln!("rusty-mux-server: removing block {block}'s history: {e}");
        }
        let slot = self.uploads.borrow_mut().remove(&block);
        match (slot, self.store.as_ref()) {
            // Transfers in flight end first; the slot clears the folder.
            (Some(slot), Some(store)) => slot.close(store.upload_path(block)),
            (None, Some(store)) => upload::discard(store.upload_path(block)),
            _ => {}
        }
    }

    /// Broadcasts queued model events and releases closed blocks' PTYs,
    /// until a pass queues nothing new.
    fn flush(&mut self) {
        loop {
            let events = self.mux.take_events();
            if events.is_empty() {
                return;
            }
            for event in events {
                self.audit_event(&event);
                if let Event::BlockClosed { block } = event {
                    // Its program may have hung up, or its spool failed, first.
                    if let Some(rt) = self.blocks.remove(&block) {
                        close(rt);
                    }
                    self.forget_history(block);
                }
                let seq = self.history.push(event.clone());
                let (Some(plain), Some(numbered)) =
                    (event_frame(None, &event), event_frame(Some(seq), &event))
                else {
                    continue;
                };
                let clients: Vec<(ClientId, bool)> = self
                    .features
                    .iter()
                    .filter(|(c, f)| {
                        self.mux
                            .client(**c)
                            .is_some_and(|client| receives(**f, client.principal(), &event))
                            && !self.focus_unseen(**f, &event)
                    })
                    .map(|(c, f)| (*c, f.contains(Features::EVENT_SEQ)))
                    .collect();
                for (client, numbers) in clients {
                    let frame = if numbers { &numbered } else { &plain };
                    self.send_frame(client, frame.clone());
                }
            }
        }
    }
}

/// Lets a closed block's program go, to be reaped, and its spool's files.
fn close(mut rt: BlockRt) {
    drop(rt.spool.take());
    if let Some(process) = rt.release(true) {
        rusty_tokio::task::spawn_local(process.reap());
    }
}

/// The most descriptors one launch takes (C75), as many as one frame can
/// bring.
const MAX_FDS: u8 = 8;

/// Refuses an exact environment a program could not be given, or that
/// names a `RUSTY_MUX_*` variable: those are the server's to set, and an
/// agent launch must not reach the socket (C75).
fn check_env(env: &[(String, String)]) -> Result<(), Refusal> {
    for (name, value) in env {
        if name.is_empty() || name.contains(['=', '\0']) || value.contains('\0') {
            return Err(format!("bad_launch(env): `{name}` can't be set").into());
        }
        if name.starts_with("RUSTY_MUX_") {
            return Err(format!("bad_launch(env): `{name}` is the server's to set").into());
        }
    }
    Ok(())
}

/// The `want` descriptors a launch's frame passed, or why not.
fn passed_fds(want: u8, passed: Passed) -> Result<Vec<Fd>, Refusal> {
    if want > MAX_FDS {
        return Err(format!("bad_launch(fds): at most {MAX_FDS} descriptors").into());
    }
    if want > 0 && cfg!(not(target_os = "linux")) {
        return Err("unsupported: passing descriptors needs Linux".into());
    }
    let fds = match passed {
        Passed::None => Vec::new(),
        Passed::Fds(fds) => fds,
        Passed::Bad(why) => return Err(format!("bad_launch(fds): {why}").into()),
    };
    if fds.len() != usize::from(want) {
        let got = fds.len();
        return Err(format!(
            "bad_launch(fds): the launch asks for {want} and its frame passed {got}"
        )
        .into());
    }
    Ok(fds)
}

/// The time of day in UTC, as `HH:MM:SS UTC`, for a line shown in a block.
fn utc_clock() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let day = secs % 86_400;
    format!(
        "{:02}:{:02}:{:02} UTC",
        day / 3600,
        day % 3600 / 60,
        day % 60
    )
}

/// The server's `config` with what `launch` asks for instead. A relative
/// working directory would depend on where the server started, so it is
/// refused, as is one that is not a directory.
fn launched(config: &Config, launch: &Launch) -> Result<Config, Refusal> {
    let mut config = config.clone();
    if let Some(cwd) = &launch.cwd {
        let path = std::path::Path::new(cwd);
        if !path.is_absolute() {
            return Err(format!("cwd `{cwd}` is not an absolute path").into());
        }
        if !path.is_dir() {
            return Err(format!("cwd `{cwd}` is not a directory").into());
        }
        config.cwd = cwd.into();
    }
    if let Some(program) = &launch.program {
        config.program = program.command.clone().into();
        config.args = program.args.iter().map(Into::into).collect();
    }
    Ok(config)
}

/// Whether a client with `features` is sent `event`: a status event only
/// with [`Features::STATUS`], a pwd or title event only with
/// [`Features::TERMINAL_EVENTS`], so older clients never see a kind they
/// can't decode.
fn receives(features: Features, principal: &Principal, event: &Event) -> bool {
    let needs = match event {
        Event::BlockStatus { .. } => Features::STATUS,
        Event::PwdChanged { .. } | Event::TitleChanged { .. } => Features::TERMINAL_EVENTS,
        Event::ProgramExited { .. }
        | Event::Bell { .. }
        | Event::ProgressChanged { .. }
        | Event::Notification { .. } => Features::PROGRAM_EVENTS,
        Event::ProcessChanged { .. } => Features::PROCESS,
        Event::PortsChanged { .. } => Features::PORTS,
        Event::KeymapChanged { .. } => Features::KEYMAP,
        Event::SessionRenamed { .. }
        | Event::WindowRenamed { .. }
        | Event::BlockRenamed { .. }
        | Event::ClientRenamed { .. } => Features::LABELS,
        Event::LayoutChanged { .. } => Features::LAYOUT,
        Event::FloatsChanged { .. } => Features::FLOATS,
        Event::ClientConnectionChanged { .. } => Features::IDENTITY,
        Event::ClipboardWritten { .. } | Event::StatusRemoved { .. } => {
            Features::MORE_PROGRAM_EVENTS
        }
        Event::PluginEvent { .. } => Features::PLUGIN_EVENTS,
        Event::ActiveWindowChanged { .. } => Features::ACTIVE_WINDOW,
        Event::ConfigReloaded => Features::CONFIG_RELOAD,
        Event::WindowMoved { .. } => Features::LAYOUT_EDIT,
        Event::FocusChanged { .. } => Features::FOCUS,
        Event::GrantChanged { .. } => Features::INPUT_GATE,
        Event::ShareChanged { .. } => Features::SHARING,
        Event::TailscaleStatusChanged { .. } if !is_tailnet(principal) => return false,
        Event::TailscaleStatusChanged { .. } => Features::TAILSCALE_STATUS,
        _ => Features::NONE,
    };
    features.contains(needs)
}

/// Whether `principal` came in over the tailnet (`ts:` or `ts-node:`): the
/// only connections told where the node stands (C27, D265).
fn is_tailnet(principal: &Principal) -> bool {
    let id = principal.id();
    id.starts_with("ts:") || id.starts_with("ts-node:")
}

/// A principal for tests, which build a state without a peer check.
/// A new block's screen: `grid` and a fresh parser, with DEC mode 2027
/// (grapheme clustering) set when `clustering`. Set through the parser, so
/// DECRQM reports it, a program can reset it, and the checkpoint carries it
/// to every client.
pub(crate) fn fresh_screen(mut grid: Grid, clustering: bool) -> (Grid, AnsiParser) {
    let mut parser = AnsiParser::new();
    if clustering {
        parser.advance(&mut grid, b"\x1b[?2027h");
    }
    (grid, parser)
}

#[cfg(test)]
pub(crate) fn test_owner() -> Principal {
    Principal::unix(1000, Some("tester".into())).expect("valid")
}

/// Reports a model call that fails only if the server's state and the
/// model's disagree.
/// Announces the status records that ended, then a state change, if any.
fn announce_status(mux: &mut Mux, block: BlockId, status: terminal::Absorbed) {
    for id in status.removed {
        in_step("status removed", mux.note_status_removed(block, id));
    }
    if status.changed {
        in_step("status", mux.note_status(block));
    }
}

fn in_step(what: &str, result: Result<(), rusty_mux_core::Error>) {
    if let Err(err) = result {
        eprintln!("rusty-mux-server: model out of step on {what}: {err}");
    }
}

fn event_frame(seq: Option<u64>, event: &Event) -> Option<Vec<u8>> {
    let message = Message::Event {
        seq,
        event: event.clone(),
    };
    encode(&message)
        .map_err(|err| eprintln!("rusty-mux-server: encoding an event: {err}"))
        .ok()
}

/// A `TAKEOVER` client's tokens. `current` is the one its last Welcome
/// carried, and `confirmed` the one it last proved it holds, by presenting
/// it in a takeover or by sending a request after the Welcome that carried
/// it. A takeover whose Welcome never arrived leaves the client holding
/// only `confirmed`, so both are accepted; once the client proves
/// `current`, the older token stops working.
#[derive(Debug, Clone, Copy)]
struct Tokens {
    current: Uuid,
    confirmed: Option<Uuid>,
}

/// Why a request was refused, sent back as [`Message::Failed`].
#[derive(Debug)]
struct Refusal {
    reason: String,
    code: Option<Code>,
}

impl From<rusty_mux_core::Error> for Refusal {
    fn from(err: rusty_mux_core::Error) -> Self {
        use rusty_mux_core::Error as E;
        let code = match err {
            E::UnknownSession(_)
            | E::UnknownWindow(_)
            | E::UnknownBlock(_)
            | E::UnknownClient(_) => Some(Code::NotFound),
            _ => None,
        };
        Self {
            reason: err.to_string(),
            code,
        }
    }
}

impl From<crate::controls::Limit> for Refusal {
    fn from(limit: crate::controls::Limit) -> Self {
        Self {
            reason: limit.to_string(),
            code: Some(Code::LimitReached),
        }
    }
}

impl From<String> for Refusal {
    fn from(reason: String) -> Self {
        Self { reason, code: None }
    }
}

impl From<&str> for Refusal {
    fn from(reason: &str) -> Self {
        reason.to_owned().into()
    }
}

enum Outcome {
    Done(Option<Uuid>),
    Attached(BlockId),
    /// Encoded messages answering the request, in order.
    Reply(Vec<Vec<u8>>),
    Write(PtyWrite),
    /// Answered later, by the task the request started; resolves once it
    /// has.
    Later(oneshot::Receiver<()>),
    /// A read of the host's files (`terminal.list-dir`,
    /// `terminal.download`), to run off this thread; its text is the reply.
    Blocking {
        method: &'static str,
        work: Blocking,
    },
}

/// What a [`Outcome::Blocking`] runs.
type Blocking = Box<dyn FnOnce() -> Result<String, String> + Send>;

/// A call argument as the text a plugin takes: its values travel as text.
fn plugin_arg(value: Value) -> Result<String, &'static str> {
    Ok(match value {
        Value::Text(t) => t,
        Value::Id(id) => id.to_string(),
        Value::Cells(n) => n.to_string(),
        Value::Lines(n) => n.to_string(),
        Value::Flag(b) => b.to_string(),
        Value::Words(w) => w.join(" "),
        Value::Bytes(_) => return Err("a plugin takes no byte arguments"),
    })
}

/// The line count `param` holds, 0 when left out.
fn lines(named: &[(&str, Value)], param: &str) -> u32 {
    named
        .iter()
        .find_map(|(name, value)| match value {
            Value::Lines(n) if *name == param => Some(*n),
            _ => None,
        })
        .unwrap_or_default()
}

/// `terminal.format`'s options from its arguments, which the catalog
/// checked: a flag left out is off.
fn capture(named: &[(&str, Value)]) -> terminal::Capture {
    let flag = |param| {
        named
            .iter()
            .any(|(name, value)| *name == param && *value == Value::Flag(true))
    };
    terminal::Capture {
        // Required, so always there.
        history: lines(named, "history"),
        trim: flag("trim"),
        unwrap: flag("unwrap"),
        vt: flag("vt"),
    }
}

/// `terminal.history`: the spooled lines `named` asks for, as
/// `terminal.format` would show them in `grid`, the block's.
/// `rt`'s history past its scrollback and its screen, as one text, or why
/// it is too long to archive.
fn transcript(rt: &BlockRt) -> Result<String, Refusal> {
    let capture = terminal::Capture {
        history: u32::MAX,
        trim: true,
        unwrap: false,
        vt: false,
    };
    let past = match &rt.spool {
        Some(spool) => {
            // One read gives at most READ_MAX lines; a longer history
            // would be archived short, and the block deleted with the rest.
            if spool.lines() > spool::READ_MAX {
                return Err(format!(
                    "archive-block: the history is over {} lines, more than one archive record keeps",
                    spool::READ_MAX
                )
                .into());
            }
            let read = spool
                .read(0, spool.lines())
                .map_err(|e| format!("archive-block: reading the history: {e}"))?;
            format_history(&read, &rt.grid, capture, archive::MAX_TRANSCRIPT)
                .map_err(|_| "archive-block: the transcript is too long to archive")?
        }
        // Spooling stopped (a write failed): what it kept is still on disk,
        // and closing the block would delete it unarchived.
        None => {
            return Err(
                "archive-block: the block's history is not being kept, so it cannot be archived whole"
                    .into(),
            );
        }
    };
    let screen = terminal::format(&rt.grid, capture, archive::MAX_TRANSCRIPT)
        .ok_or("archive-block: the transcript is too long to archive")?;
    if past.is_empty() {
        return Ok(screen);
    }
    if past.len() + screen.len() >= archive::MAX_TRANSCRIPT {
        return Err("archive-block: the transcript is too long to archive".into());
    }
    Ok(format!("{past}\n{screen}"))
}

/// `text` with anything that would break a header line made a space.
fn one_line(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

fn history(spool: Option<&Spool>, grid: &Grid, named: &[(&str, Value)]) -> Result<String, Refusal> {
    let spool = spool.ok_or(
        "no history is kept past this block's scrollback: the server keeps no state, \
         or writing it failed",
    )?;
    let capture = capture(named);
    let read = spool
        .read(lines(named, "skip").into(), capture.history.into())
        .map_err(|e| format!("reading the history: {e}"))?;
    format_history(&read, grid, capture, REPLY_MAX)
}

/// Spilled lines `read`, oldest first, as `terminal.format` shows them
/// in `like`, the grid that spilled them, with `capture`, refused past
/// `max` bytes.
fn format_history(
    read: &[Vec<u8>],
    like: &Grid,
    capture: terminal::Capture,
    max: usize,
) -> Result<String, Refusal> {
    let Some(above) = read.len().checked_sub(1) else {
        return Ok(String::new());
    };
    let read: Vec<&[u8]> = read.iter().map(Vec::as_slice).collect();
    let grid = rusty_term_core::checkpoint::spilled_grid(&read, like)
        .map_err(|e| format!("the history is damaged: {e}"))?;
    let capture = terminal::Capture {
        history: u32::try_from(above).unwrap_or(u32::MAX),
        ..capture
    };
    terminal::format(&grid, capture, max)
        .ok_or_else(|| format!("terminal.history reply exceeds {max} bytes").into())
}

/// Encodes the messages answering a `what` request, all or nothing: a reply
/// over [`REPLY_MAX`] is refused before any of it is sent.
fn reply(what: &str, messages: &[Message]) -> Result<Outcome, Refusal> {
    let mut size = 0;
    let mut frames = Vec::with_capacity(messages.len());
    for message in messages {
        let frame = encode(message).map_err(|e| format!("{what}: {e}"))?;
        size += frame.len();
        if size > REPLY_MAX {
            return Err(format!("{what} reply exceeds {REPLY_MAX} bytes").into());
        }
        frames.push(frame);
    }
    Ok(Outcome::Reply(frames))
}

/// Checks every block's foreground process group and echo mode each
/// [`PROCESS_POLL`], until the server's state is dropped. Holding it
/// weakly, the poll never keeps a stopped server's state alive.
pub(crate) async fn watch_processes(state: Weak<RefCell<State>>) {
    loop {
        rusty_tokio::time::sleep(PROCESS_POLL).await;
        let Some(shared) = state.upgrade() else {
            return;
        };
        shared.borrow_mut().check_processes();
    }
}

/// Reads a block's PTY until its program exits. After output arrives, or
/// when a key's echo grace ends, it reads until the PTY is empty, then acks
/// the keys whose grace that covers.
async fn pump(shared: Shared, block: BlockId, pty: Rc<Pty>, wake: Rc<Notify>) {
    let mut buf = vec![0; CHUNK];
    'run: loop {
        let due = shared.borrow().echo_due(block);
        let grace = async {
            match due {
                Some(due) => {
                    rusty_tokio::time::sleep_until(rusty_tokio::time::Instant::from_std(due)).await;
                }
                None => std::future::pending().await,
            }
        };
        let read = rusty_tokio::select! {
            biased;
            read = pty.read(&mut buf) => Some(read),
            () = wake.notified() => None,
            () = grace => None,
        };
        if let Some(read) = read
            && !forward(&shared, block, &pty, read, &buf).await
        {
            break;
        }
        loop {
            let at = Instant::now();
            let read = match pty.try_read(&mut buf) {
                Ok(Some(n)) => Ok(n),
                Ok(None) => {
                    shared.borrow_mut().drained(block, at);
                    break;
                }
                Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(err) => Err(err),
            };
            if !forward(&shared, block, &pty, read, &buf).await {
                break 'run;
            }
        }
    }
    let process = shared.borrow_mut().hang_up(block);
    let status = match process {
        Some(process) => process.reap().await,
        None => None,
    };
    shared.borrow_mut().exited(block, status);
}

/// Feeds a plugin's drawing to its block until it ends (C66).
async fn plugin_pump(
    shared: Shared,
    block: BlockId,
    ty: String,
    mut notes: UnboundedReceiver<Note>,
) {
    // A plugin draws on the same budget as a client types (C23): one that
    // outruns it is ended, not slowed, since its notes queue without bound.
    let controls = shared.borrow().config.controls;
    let mut budget = crate::controls::Bucket::new(&controls, Instant::now());
    let mut how = "closed";
    while let Some(note) = notes.recv().await {
        match note {
            Note::Draw(bytes) if budget.take(&controls, Instant::now(), bytes.len()).is_err() => {
                let line =
                    "\r\n\x1b[31mplugin failed: it draws faster than the rate limit\x1b[0m\r\n";
                drop(shared.borrow_mut().output(block, line.as_bytes()));
                how = "rate-limit";
                break;
            }
            Note::Methods(methods) => shared.borrow_mut().plugin_methods(block, methods),
            // Events are paid for from the same budget as drawing.
            Note::Event { name, value }
                if budget
                    .take(&controls, Instant::now(), name.len() + value.len())
                    .is_err() =>
            {
                drop((name, value));
                let line = "\r\n\x1b[31mplugin failed: it raises events faster than the rate limit\x1b[0m\r\n";
                drop(shared.borrow_mut().output(block, line.as_bytes()));
                how = "rate-limit";
                break;
            }
            Note::Event { name, value } => shared.borrow_mut().plugin_event(block, name, value),
            Note::Draw(bytes) => drop(shared.borrow_mut().output(block, &bytes)),
            Note::Exit => {
                how = "exit";
                break;
            }
            Note::Failed(why) => {
                let line = format!("\r\n\x1b[31mplugin failed: {why}\x1b[0m\r\n");
                drop(shared.borrow_mut().output(block, line.as_bytes()));
                how = "failed";
                break;
            }
        }
    }
    // The audit comes first and whatever became of the block: a closed block
    // is already gone from the map, and its plugin's end is still recorded.
    let mut state = shared.borrow_mut();
    // A server stopping has recorded it already: this pump may never run.
    if !state.plugin_ends.remove(&block) {
        state.audit(
            "plugin-end",
            &[("block", &block), ("type", &ty), ("how", &how)],
        );
    }
    state.plugin_ended(block);
}

/// Feeds one read's output to the block and writes the terminal's replies
/// to queries back. Whether to go on reading: not at the end of the output
/// or after an error.
async fn forward(
    shared: &Shared,
    block: BlockId,
    pty: &Pty,
    read: std::io::Result<usize>,
    buf: &[u8],
) -> bool {
    let n = match read {
        Ok(0) => return false,
        Ok(n) => n,
        Err(err) => {
            eprintln!("rusty-mux-server: reading block {block}: {err}");
            return false;
        }
    };
    let replies = shared.borrow_mut().output(block, &buf[..n]);
    if !replies.is_empty()
        && let Err(err) = pty.write_all(&replies).await
    {
        eprintln!("rusty-mux-server: answering block {block}: {err}");
        return false;
    }
    // A flooding PTY is always readable; yield so input and client writes
    // get their turn between chunks.
    rusty_tokio::task::yield_now().await;
    true
}

#[cfg(all(test, unix))]
impl State {
    pub(crate) fn test_client(&self) -> ClientId {
        *self.clients.keys().next().unwrap()
    }
    pub(crate) fn test_token(&self, client: ClientId) -> Uuid {
        self.tokens[&client].current
    }
    pub(crate) fn test_checkpoint(&self, client: ClientId, data: Vec<u8>) {
        assert!(self.clients[&client].checkpoint(
            BlockId::from_uuid(Uuid::nil()),
            data,
            Vec::new()
        ));
    }
    pub(crate) fn test_send(&mut self, client: ClientId, data: Vec<u8>) {
        self.send_frame(client, data);
    }
    pub(crate) fn test_queue(&self, client: ClientId) -> Rc<std::cell::Cell<usize>> {
        self.clients[&client].test_queue()
    }
}

// These start `/bin/sh`.
#[cfg(all(test, unix))]
mod regression {
    use super::*;
    use crate::ConsoleHost;
    use crate::checkpoint::Receiver;
    use crate::outbox::{Inbox, outbox};
    use rusty_tokio::{Builder, LocalOptions};

    fn runtime() -> rusty_tokio::LocalRuntime {
        Builder::new_current_thread()
            .build_local(&LocalOptions::default())
            .unwrap()
    }

    /// Dropping the state ends the poll; nothing else need stop it.
    #[test]
    fn the_process_poll_ends_with_the_state() {
        runtime().block_on(async {
            let shared = State::shared(
                Config {
                    program: "/bin/sh".into(),
                    args: vec![],
                    cwd: "/".into(),
                    console_host: ConsoleHost::default(),
                    state_dir: None,
                    protected: Default::default(),
                    git_bases: Default::default(),
                    park_after: None,
                    controls: Default::default(),
                    plugins: Default::default(),
                    grapheme_clustering: false,
                    config_file: None,
                },
                None,
            );
            let poll = rusty_tokio::task::spawn_local(watch_processes(Rc::downgrade(&shared)));
            // One pass over an empty state first.
            rusty_tokio::time::sleep(PROCESS_POLL * 2).await;
            assert!(!poll.is_finished());
            drop(shared);
            rusty_tokio::time::timeout(PROCESS_POLL * 4, poll)
                .await
                .expect("the poll outlived the state")
                .unwrap();
        });
    }

    fn fixture() -> (Shared, ClientId, BlockId, Inbox) {
        fixture_with(false)
    }

    /// [`fixture`] with the config's `grapheme_clustering` set to `clustering`.
    fn fixture_with(clustering: bool) -> (Shared, ClientId, BlockId, Inbox) {
        let shared = State::shared(
            Config {
                program: "/bin/sh".into(),
                args: vec![],
                cwd: "/".into(),
                console_host: ConsoleHost::default(),
                state_dir: None,
                protected: Default::default(),
                git_bases: Default::default(),
                park_after: None,
                controls: Default::default(),
                plugins: Default::default(),
                grapheme_clustering: clustering,
                config_file: None,
            },
            None,
        );
        let (out, inbox, _) = outbox();
        let mut state = shared.borrow_mut();
        let client = state.connect(
            out,
            test_owner(),
            Transport::Socket,
            Features::CHECKPOINT_V6,
            None,
            None,
        );
        let session = state.mux.create_session("s").unwrap();
        let window = state.mux.create_window(session, "w").unwrap();
        let Outcome::Done(Some(id)) = state
            .create_block(
                &shared,
                client,
                window,
                Size::new(80, 24).unwrap(),
                &Launch::default(),
                Vec::new(),
                None,
            )
            .unwrap()
        else {
            panic!()
        };
        drop(state);
        (shared, client, BlockId::from_uuid(id), inbox)
    }

    /// All blocks together keep to the image budget: the oldest block's
    /// oldest images go first (C53, D395, D463), the oldest by when the
    /// server took the block on, not by id.
    #[test]
    fn the_server_wide_image_budget_drops_the_oldest_blocks_images() {
        const IMAGE: &str = "\x1b_Ga=t,f=32,s=1,v=2,i=";
        let put = |id: u32| format!("{IMAGE}{id};/wAA//8AAP8=\x1b\\").into_bytes();
        runtime().block_on(async {
            let (shared, client, first, _inbox) = fixture();
            let mut state = shared.borrow_mut();
            let session = state.mux.create_session("s2").unwrap();
            let window = state.mux.create_window(session, "w2").unwrap();
            let Outcome::Done(Some(id)) = state
                .create_block(
                    &shared,
                    client,
                    window,
                    Size::new(80, 24).unwrap(),
                    &Launch::default(),
                    Vec::new(),
                    None,
                )
                .unwrap()
            else {
                panic!()
            };
            let second = BlockId::from_uuid(id);
            assert!(
                state.blocks[&first].born < state.blocks[&second].born,
                "a later block is younger"
            );
            // Age, not id: the block with the higher id is made the older,
            // so a pick by lowest id would drop the wrong block's images.
            let (older, newer) = if first < second {
                (second, first)
            } else {
                (first, second)
            };
            state.blocks.get_mut(&older).unwrap().born = 0;
            state.blocks.get_mut(&newer).unwrap().born = 1;
            // One image is 1 x 2 pixels, 8 bytes; room for three.
            state.image_cap = 24;
            state.blocks.get_mut(&older).unwrap().unsaved = false;
            state.output(older, &put(1));
            state.output(newer, &put(1));
            state.output(newer, &put(2));
            assert_eq!(state.blocks[&older].grid.image_bytes(), 8);
            state.blocks.get_mut(&older).unwrap().unsaved = false;
            state.output(newer, &put(3));
            let bytes = |state: &State, b| state.blocks[&b].grid.image_bytes();
            assert_eq!((bytes(&state, older), bytes(&state, newer)), (0, 24));
            state.output(newer, &put(4));
            let ids: Vec<u32> = state.blocks[&newer]
                .grid
                .image_shapes()
                .iter()
                .map(|s| s.id)
                .collect();
            assert_eq!(ids, [2, 3, 4], "then its own oldest");
            assert!(
                state.blocks[&older].unsaved,
                "a saved screen forgets them too"
            );
        });
    }

    /// The Output bytes for `block` queued in `inbox` so far.
    async fn queued_output(inbox: &mut Inbox, block: BlockId) -> Vec<u8> {
        let mut bytes = Vec::new();
        while let Ok(Some(frame)) =
            rusty_tokio::time::timeout(Duration::from_millis(50), inbox.next()).await
        {
            if let Ok(Some((Message::Output { block: b, data }, _))) =
                rusty_mux_proto::decode(&frame)
                && b == block
            {
                bytes.extend(data);
            }
        }
        bytes
    }

    /// A pixel-free client hears of a budget drop as a delete: after the
    /// output that declared the newer image, and, for a block whose output
    /// stopped inside a sequence, only where that sequence ends (C53, D463).
    #[test]
    fn a_budget_drop_reaches_a_pixel_free_client_as_a_delete_in_order() {
        let put =
            |id: u32| format!("\x1b_Ga=t,f=32,s=1,v=2,i={id};/wAA//8AAP8=\x1b\\").into_bytes();
        let find = |hay: &[u8], needle: &[u8]| hay.windows(needle.len()).position(|w| w == needle);
        runtime().block_on(async {
            let (shared, owner, victim, _owner_inbox) = fixture();
            let (out, mut inbox, _) = outbox();
            {
                let mut state = shared.borrow_mut();
                let client = state.connect_with(
                    out,
                    test_owner(),
                    Transport::Socket,
                    Features::CHECKPOINT_V6.union(Features::IMAGES),
                    None,
                    None,
                    true,
                );
                assert!(state.lazy_images.contains(&client), "granted");
                state.mux.attach(client, victim).unwrap();
                state.send_snapshot(client, victim);
                state.output(victim, &put(1));
            }
            queued_output(&mut inbox, victim).await;

            // Same block: the declaration of 2 goes before the delete of 1.
            {
                let mut state = shared.borrow_mut();
                state.image_cap = 8;
                state.output(victim, &put(2));
            }
            let got = queued_output(&mut inbox, victim).await;
            let declared = find(&got, b"a=s,i=2").expect("2 declared");
            let deleted = find(&got, &rusty_term_core::kitty_lazy::delete(1)).expect("1 deleted");
            assert!(declared < deleted, "{got:?}");

            // Another block's image drops this one's while its output is
            // inside an OSC: the delete waits for the OSC's end.
            {
                let mut state = shared.borrow_mut();
                state.output(victim, b"\x1b]0;ti");
                let session = state.mux.create_session("s2").unwrap();
                let window = state.mux.create_window(session, "w2").unwrap();
                let Outcome::Done(Some(id)) = state
                    .create_block(
                        &shared,
                        owner,
                        window,
                        Size::new(80, 24).unwrap(),
                        &Launch::default(),
                        Vec::new(),
                        None,
                    )
                    .unwrap()
                else {
                    panic!()
                };
                state.output(BlockId::from_uuid(id), &put(3));
                assert_eq!(state.blocks[&victim].grid.image_bytes(), 0, "dropped");
            }
            let got = queued_output(&mut inbox, victim).await;
            assert_eq!(
                find(&got, &rusty_term_core::kitty_lazy::delete(2)),
                None,
                "{got:?}"
            );
            shared.borrow_mut().output(victim, b"tle\x07z");
            let got = queued_output(&mut inbox, victim).await;
            let mut want = b"tle\x07".to_vec();
            want.extend(rusty_term_core::kitty_lazy::delete(2));
            want.push(b'z');
            assert_eq!(got, want);
        });
    }

    /// A parked block's images count, and the block is woken to drop them.
    #[test]
    fn parked_images_count_toward_the_budget() {
        let put =
            |id: u32| format!("\x1b_Ga=t,f=32,s=1,v=2,i={id};/wAA//8AAP8=\x1b\\").into_bytes();
        runtime().block_on(async {
            let (shared, _client, block, _inbox) = fixture();
            let mut state = shared.borrow_mut();
            state.output(block, &put(1));
            state.output(block, &put(2));
            let rt = state.blocks.get_mut(&block).unwrap();
            rt.unsaved = false;
            assert_eq!(state.park_idle(Duration::ZERO), 1);
            assert!(state.blocks[&block].is_parked());
            assert_eq!(
                state.blocks[&block].image_bytes(),
                16,
                "counted while parked"
            );
            state.image_cap = 8;
            state.enforce_image_cap();
            assert!(!state.blocks[&block].is_parked(), "woken to drop");
            assert_eq!(state.blocks[&block].image_bytes(), 8);
        });
    }

    /// An idle block parks, and its next output or attach finds the
    /// screen as it was (C22).
    #[test]
    fn an_idle_block_is_parked_and_wakes_on_use() {
        runtime().block_on(async {
            let (shared, client, block, mut inbox) = fixture();
            let mut state = shared.borrow_mut();
            state.output(block, b"before parking\r\n");
            let rt = state.blocks.get_mut(&block).unwrap();
            rt.unsaved = false;
            rt.active = Instant::now() - Duration::from_secs(3600);
            assert_eq!(state.park_idle(Duration::from_secs(60)), 1);
            assert!(state.blocks[&block].is_parked());
            // Listings read no screen.
            assert_eq!(state.park_idle(Duration::from_secs(60)), 0);
            // An attach wakes it and sends the text.
            state.send_snapshot(client, block);
            assert!(!state.blocks[&block].is_parked());
            assert!(
                terminal::format(&state.blocks[&block].grid, Default::default(), REPLY_MAX)
                    .unwrap()
                    .contains("before parking")
            );
            // Output wakes it too, and goes on from the old screen.
            let rt = state.blocks.get_mut(&block).unwrap();
            rt.active = Instant::now() - Duration::from_secs(3600);
            state.park_idle(Duration::from_secs(60));
            assert!(state.blocks[&block].is_parked());
            state.output(block, b"after waking\r\n");
            let text = terminal::format(&state.blocks[&block].grid, Default::default(), REPLY_MAX)
                .unwrap();
            assert!(text.contains("before parking") && text.contains("after waking"));
            drop(state);
            drop(inbox.next());
            drop(shared);
        });
    }

    /// The text of `block`'s screen, read from its saved bytes so a parked
    /// block is read as it will wake, without waking it.
    fn screen(state: &State, block: BlockId) -> String {
        let bytes = state.blocks[&block].screen_bytes().unwrap();
        let (grid, _) = rusty_term_core::checkpoint::decode(&bytes).unwrap();
        terminal::format(&grid, Default::default(), REPLY_MAX).unwrap()
    }

    /// Types `data` into `block` as a connection does: ask for the write,
    /// then do it with the state unborrowed.
    async fn type_into(shared: &Shared, client: ClientId, block: BlockId, req: u64, data: Vec<u8>) {
        let message = Message::Input { req, block, data };
        let Some(Pending::Write(write)) = State::request(shared, client, message) else {
            panic!("input was refused");
        };
        let taken = std::cell::Cell::new(0);
        write.pty.write_counted(&write.data, &taken).await.unwrap();
    }

    /// Waits for `done` within `limit`, polling with the state unborrowed.
    async fn until(what: &str, shared: &Shared, limit: Duration, done: impl Fn(&State) -> bool) {
        let end = Instant::now() + limit;
        while !done(&shared.borrow()) {
            assert!(Instant::now() < end, "{what}: not reached within {limit:?}");
            rusty_tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    /// The running timer parks this block after real shell output, and
    /// later use wakes it with its text. The shell computes `20+1`, so
    /// `FIRST21` is output, not the echo of what was typed.
    #[test]
    fn a_running_timer_parks_the_target_block() {
        runtime().block_on(async {
            let (shared, client, block, _inbox) = fixture();
            let after = Duration::from_millis(200);
            let limit = Duration::from_secs(20);
            {
                let mut state = shared.borrow_mut();
                state.config.park_after = Some(after);
                state.mux.attach(client, block).unwrap();
                state.mux.acquire_lease(client, block).unwrap();
            }
            // Armed before any input, so no park can be missed.
            rusty_tokio::task::spawn_local(park_periodically(Rc::downgrade(&shared), after));
            let typed = b"echo FIRST$((20+1))\r".to_vec();
            type_into(&shared, client, block, 1, typed).await;
            until("first output", &shared, limit, |s| {
                screen(s, block).contains("FIRST21")
            })
            .await;
            until("first park", &shared, limit, |s| {
                s.blocks[&block].is_parked()
            })
            .await;
            // A call wakes it with the old text, and it parks again.
            {
                let mut state = shared.borrow_mut();
                state.send_snapshot(client, block);
                assert!(!state.blocks[&block].is_parked());
                assert!(screen(&state, block).contains("FIRST21"));
            }
            until("second park", &shared, limit, |s| {
                s.blocks[&block].is_parked()
            })
            .await;
            // Typing wakes it too and the shell answers into the old screen.
            let typed = b"echo SECOND$((20+2))\r".to_vec();
            type_into(&shared, client, block, 2, typed).await;
            until("second output", &shared, limit, |s| {
                screen(s, block).contains("SECOND22")
            })
            .await;
            let state = shared.borrow();
            assert!(screen(&state, block).contains("FIRST21"));
        });
    }

    /// A pass tries at most `PER_PASS` blocks, however many are idle.
    #[test]
    fn a_pass_parks_a_bounded_number_of_blocks() {
        runtime().block_on(async {
            let (shared, _client, _block, _inbox) = fixture();
            let mut state = shared.borrow_mut();
            for _ in 0..8 {
                let mut rt = spilling_block();
                rt.spool = None;
                rt.grid.spill_evicted(false);
                rt.unsaved = false;
                rt.active = Instant::now() - Duration::from_secs(3600);
                state.blocks.insert(BlockId::from_uuid(Uuid::new_v4()), rt);
            }
            let first = state.park_idle(Duration::from_secs(60));
            assert!(first <= 4 && first > 0, "{first}");
            drop(state);
        });
    }

    /// A failed wake refuses a resize before any geometry changes.
    #[test]
    fn a_failed_wake_leaves_the_size_alone() {
        runtime().block_on(async {
            let (shared, client, block, _inbox) = fixture();
            let mut state = shared.borrow_mut();
            state.mux.acquire_lease(client, block).ok();
            let rt = state.blocks.get_mut(&block).unwrap();
            rt.unsaved = false;
            rt.active = Instant::now() - Duration::from_secs(3600);
            assert_eq!(state.park_idle(Duration::from_secs(60)), 1);
            let was = state.mux.block(block).unwrap().size();
            let rt = state.blocks.get_mut(&block).unwrap();
            rt.parked.as_mut().unwrap().snapshot.truncate(8);
            let size = Size::new(100, 30).unwrap();
            assert!(state.resize(client, block, size).is_err());
            assert_eq!(state.mux.block(block).unwrap().size(), was);
            assert!(state.blocks[&block].is_parked());
            drop(state);
        });
    }

    /// A PTY write that finishes after a takeover belongs to the old
    /// connection, whose request numbers mean nothing on the new one.
    #[test]
    fn a_write_finishing_after_a_takeover_is_not_acked() {
        runtime().block_on(async {
            let (shared, _, block, _inbox) = fixture();
            let features = Features::CHECKPOINT_V6
                .union(Features::TAKEOVER)
                .union(Features::ECHO_ACK);
            let (out, _old_inbox, old) = outbox();
            let client = shared.borrow_mut().connect(
                out,
                test_owner(),
                Transport::Socket,
                features,
                None,
                None,
            );
            let token = shared.borrow().tokens[&client].current;
            let (out, _new_inbox, new) = outbox();
            let takeover = Some(Takeover { client, token });
            let taken = shared.borrow_mut().connect(
                out,
                test_owner(),
                Transport::Socket,
                features,
                None,
                takeover,
            );
            assert_eq!(taken, client);

            let now = Instant::now();
            shared.borrow_mut().written(client, &old, (block, 7), now);
            assert_eq!(shared.borrow().echo_due(block), None, "the old key");
            shared.borrow_mut().written(client, &new, (block, 1), now);
            assert!(shared.borrow().echo_due(block).is_some(), "the new key");
        });
    }

    /// A lease silence released goes with the client when it then goes
    /// stale on the same connection, so a takeover from anywhere gives it
    /// back, not only one on the silent association.
    #[test]
    fn a_lease_released_by_silence_comes_back_on_a_stale_takeover() {
        runtime().block_on(async {
            let (shared, _, block, _inbox) = fixture();
            let features = Features::CHECKPOINT_V6.union(Features::TAKEOVER);
            let (out, _old_inbox, old) = outbox();
            let mut state = shared.borrow_mut();
            let client = state.connect(out, test_owner(), Transport::Socket, features, None, None);
            state.mux.attach(client, block).unwrap();
            state.mux.acquire_lease(client, block).unwrap();
            let token = state.tokens[&client].current;

            state.release_silent(&[(client, old.clone())]);
            assert_eq!(state.lease_of(block), None);
            state.go_stale(client);
            let (out, _new_inbox, _) = outbox();
            let takeover = Some(Takeover { client, token });
            assert_eq!(
                state.connect(
                    out,
                    test_owner(),
                    Transport::Socket,
                    features,
                    None,
                    takeover
                ),
                client
            );
            assert_eq!(state.lease_of(block), Some(client));
        });
    }

    /// A takeover must come from the client's own principal: a valid
    /// token presented by anyone else continues nothing, takes no lease,
    /// and leaves the token good for its owner (C26).
    #[test]
    fn a_takeover_by_another_principal_starts_a_client_of_its_own() {
        runtime().block_on(async {
            let (shared, _, block, _inbox) = fixture();
            let features = Features::CHECKPOINT_V6.union(Features::TAKEOVER);
            let mut state = shared.borrow_mut();
            let (out, _owner_inbox, _) = outbox();
            let client = state.connect(out, test_owner(), Transport::Socket, features, None, None);
            state.mux.attach(client, block).unwrap();
            state.mux.acquire_lease(client, block).unwrap();
            let takeover = Some(Takeover {
                client,
                token: state.tokens[&client].current,
            });

            let stranger = Principal::unix(1001, Some("other".into())).unwrap();
            let (out, _stranger_inbox, _) = outbox();
            let theirs = state.connect(
                out,
                stranger.clone(),
                Transport::Datagram,
                features,
                None,
                takeover,
            );
            assert_ne!(theirs, client);
            assert_eq!(state.mux.client(theirs).unwrap().principal(), &stranger);
            assert_eq!(state.mux.client(theirs).unwrap().attached(), None);
            assert_eq!(state.lease_of(block), Some(client));
            let mine = state.mux.client(client).unwrap();
            assert_eq!(mine.transport(), Transport::Socket);

            let (out, _new_inbox, _) = outbox();
            let again = state.connect(
                out,
                test_owner(),
                Transport::Socket,
                features,
                None,
                takeover,
            );
            assert_eq!(again, client, "the token still works for its owner");
        });
    }

    /// A window is never asked by a client of another account (C64): not
    /// by name, and not as one of "every other window".
    #[test]
    fn show_session_never_reaches_another_principal() {
        runtime().block_on(async {
            let (shared, asker, _block, _inbox) = fixture();
            let mut state = shared.borrow_mut();
            let session = state.mux.create_session("t").unwrap();
            let features = Features::CHECKPOINT_V6.union(Features::SHOW_SESSION);
            state.features.insert(asker, features);
            let stranger = Principal::unix(1001, Some("other".into())).unwrap();
            let (out, _theirs_inbox, _) = outbox();
            let theirs = state.connect(out, stranger, Transport::Socket, features, None, None);
            let (out, _mine_inbox, _) = outbox();
            let mine = state.connect(out, test_owner(), Transport::Socket, features, None, None);

            let queued = |state: &State, id: ClientId| state.clients[&id].queued();
            let (theirs_before, mine_before) = (queued(&state, theirs), queued(&state, mine));
            // By name: refused, and nothing is sent.
            let named = state.show_session(asker, session, ShowTo::Client(theirs));
            assert!(named.is_err());
            assert_eq!(queued(&state, theirs), theirs_before);
            // To every other window: done, and only the same account hears.
            assert!(state.show_session(asker, session, ShowTo::Others).is_ok());
            assert_eq!(
                queued(&state, theirs),
                theirs_before,
                "the stranger heard it"
            );
            assert!(
                queued(&state, mine) > mine_before,
                "the same account did not"
            );
        });
    }

    /// A shared server restored from its store is still shared: the
    /// restored mux keeps the lease and attach rules (C26) and refuses a
    /// sensitive replay (D391).
    #[test]
    fn a_shared_server_stays_shared_after_a_restore() {
        runtime().block_on(async {
            let dir = std::env::temp_dir()
                .join(format!("rusty-mux-shared-restore-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            let config = || Config {
                program: "/bin/sh".into(),
                args: vec![],
                cwd: "/".into(),
                console_host: ConsoleHost::default(),
                state_dir: Some(dir.clone()),
                protected: Default::default(),
                git_bases: Default::default(),
                park_after: None,
                grapheme_clustering: false,
                config_file: None,
                controls: Default::default(),
                plugins: Default::default(),
            };
            let first = State::shared(config(), None);
            first.borrow_mut().restore(&first);
            {
                let mut state = first.borrow_mut();
                let session = state.mux.create_session("s").unwrap();
                state.mux.create_window(session, "w").unwrap();
                state.save_now();
            }
            drop(first);
            let second = State::shared(config(), None);
            second.borrow_mut().share_leases(test_owner());
            second.borrow_mut().restore(&second);
            {
                let state = second.borrow();
                assert_eq!(state.mux.sessions().count(), 1, "restored");
                assert!(state.mux.is_shared(), "still shared after a restore");
            }
            drop(second);
            let _ = std::fs::remove_dir_all(&dir);
        });
    }

    /// A record marked sensitive is not replayed on a server other
    /// accounts share (Nano, D391); an unmarked one is.
    #[test]
    fn a_sensitive_record_is_not_replayed_on_a_shared_server() {
        runtime().block_on(async {
            let (shared, account, block, _inbox) = fixture();
            let mut state = shared.borrow_mut();
            let dir = std::env::temp_dir()
                .join(format!("rusty-mux-replay-shared-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            state.store = Some(Store::open(dir.clone()).expect("store"));
            for (id, sensitive) in [
                ("000000000001-aaaaaaaa", true),
                ("000000000002-bbbbbbbb", false),
            ] {
                let record = archive::Record {
                    id,
                    when: 1,
                    exit: "code:0",
                    card: "",
                    label: "",
                    why: "",
                    by: "",
                    block: "",
                    program: "sh",
                    sensitive,
                };
                archive::write(&dir, &record, "REPLAYED").expect("record");
            }
            state.share_leases(test_owner());
            let window = state.mux.block(block).expect("block").window();
            let size = Size::new(80, 24).expect("size");
            let refused = state
                .archive_replay(account, window, size, "000000000001-aaaaaaaa")
                .err()
                .map(|r| r.reason);
            assert!(
                refused.as_deref().is_some_and(|r| r.contains("sensitive")),
                "{refused:?}"
            );
            let replayed = state.archive_replay(account, window, size, "000000000002-bbbbbbbb");
            assert!(matches!(replayed, Ok(Outcome::Done(Some(_)))));
            drop(state);
            let _ = std::fs::remove_dir_all(&dir);
        });
    }

    /// A client's actions are listed and run by its own principal, and by
    /// the server's own account, never by another account (C44).
    #[test]
    fn client_actions_stay_with_their_principal_and_the_owner() {
        runtime().block_on(async {
            let (shared, _asker, _block, _inbox) = fixture();
            let mut state = shared.borrow_mut();
            let features = Features::CHECKPOINT_V6.union(Features::CLIENT_ACTIONS);
            let other = || Principal::unix(1001, Some("other".into())).unwrap();
            let mut inboxes = Vec::new();
            let mut join = |state: &mut State, who: Principal| {
                let (out, inbox, _) = outbox();
                inboxes.push(inbox);
                state.connect(out, who, Transport::Socket, features, None, None)
            };
            let window = join(&mut state, other());
            let same = join(&mut state, other());
            let stranger = join(
                &mut state,
                Principal::unix(1002, Some("third".into())).unwrap(),
            );
            let owner = join(&mut state, test_owner());
            for id in [window, same, stranger, owner] {
                state.features.insert(id, features);
            }
            state.serve_as(test_owner());
            let told = vec!["zoom".to_owned(), "open-switcher".to_owned()];
            assert!(state.set_actions(window, told).is_ok());
            assert!(state.set_actions(window, vec!["Bad Name".into()]).is_err());
            assert!(
                state
                    .set_actions(window, vec!["a".into(), "a".into()])
                    .is_err()
            );

            let queued = |state: &State, id: ClientId| state.clients[&id].queued();
            let before = queued(&state, window);
            // Its own principal, and the server's account, may.
            assert!(state.list_actions(same, 1, window).is_ok());
            assert!(state.list_actions(owner, 1, window).is_ok());
            assert!(state.run_action(same, window, "zoom".into()).is_ok());
            assert!(
                state
                    .run_action(owner, window, "open-switcher".into())
                    .is_ok()
            );
            assert!(queued(&state, window) > before, "it was not asked");
            // Another account may not, and nothing is sent.
            let before = queued(&state, window);
            assert!(state.list_actions(stranger, 1, window).is_err());
            assert!(state.run_action(stranger, window, "zoom".into()).is_err());
            assert_eq!(queued(&state, window), before);
            // An action it never told, itself, and a client that is gone.
            assert!(state.run_action(same, window, "close".into()).is_err());
            assert!(state.run_action(window, window, "zoom".into()).is_err());
            state.drop_client(window);
            assert!(state.run_action(same, window, "zoom".into()).is_err());
        });
    }

    /// A replay holds a block, so it meets the same block limit (C23).
    #[test]
    fn a_replay_meets_the_block_limit() {
        runtime().block_on(async {
            let (shared, client, block, _inbox) = fixture();
            let mut state = shared.borrow_mut();
            let dir =
                std::env::temp_dir().join(format!("rusty-mux-replay-limit-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            state.store = Some(Store::open(dir.clone()).expect("store"));
            let record = archive::Record {
                id: "000000000001-aaaaaaaa",
                when: 1,
                exit: "code:0",
                card: "",
                label: "",
                why: "",
                by: "",
                block: "",
                program: "sh",
                sensitive: false,
            };
            archive::write(&dir, &record, "REPLAYED").expect("record");
            state.config.controls.blocks = 1;
            let window = state.mux.block(block).expect("block").window();
            let size = Size::new(80, 24).expect("size");
            let refused = state.archive_replay(client, window, size, "000000000001-aaaaaaaa");
            assert!(refused.is_err(), "one block already fills the limit");
            assert_eq!(state.blocks.len(), 1, "nothing was added");
            state.config.controls.blocks = 2;
            let allowed = state.archive_replay(client, window, size, "000000000001-aaaaaaaa");
            assert!(matches!(allowed, Ok(Outcome::Done(Some(_)))));
            drop(state);
            let _ = std::fs::remove_dir_all(&dir);
        });
    }

    /// An open block of a shared server whose creator is not connected has
    /// no one to ask: that is unreachable, not "takes input from anyone".
    #[test]
    fn a_lease_request_with_the_creator_away_is_unreachable() {
        runtime().block_on(async {
            let (shared, _, block, _inbox) = fixture();
            let mut state = shared.borrow_mut();
            state.share_leases(test_owner());
            let features = Features::CHECKPOINT_V6.union(Features::LEASE_REQUESTS);
            let guest_principal = Principal::unix(1001, Some("other".into())).unwrap();
            // The session's creator is a principal with no connection.
            let session = state.mux.sessions().next().unwrap().id();
            let away = Principal::unix(1002, Some("away".into())).unwrap();
            state.mux.set_creator(session, away).unwrap();
            let (out, _inbox, _) = outbox();
            let guest = state.connect(
                out,
                guest_principal,
                Transport::Socket,
                features,
                None,
                None,
            );
            assert_eq!(state.mux.lease_askees(block), Ok(Vec::new()));
            let refused = state.request_lease(guest, block).err().map(|r| r.reason);
            assert!(
                refused
                    .as_deref()
                    .is_some_and(|r| r.contains("owner_unreachable")),
                "{refused:?}"
            );
        });
    }

    /// A watcher whose share ran out takes its connection over and gets no
    /// screen: the attachment ended with the share (C14).
    #[test]
    fn a_takeover_after_a_shares_end_gets_no_screen() {
        runtime().block_on(async {
            let (shared, account, block, _inbox) = fixture();
            let mut state = shared.borrow_mut();
            state.share_leases(test_owner());
            let features = Features::CHECKPOINT_V6.union(Features::TAKEOVER);
            let guest_principal = Principal::unix(1001, Some("other".into())).unwrap();
            let (out, _old_inbox, _) = outbox();
            let guest = state.connect(
                out,
                guest_principal.clone(),
                Transport::Socket,
                features,
                None,
                None,
            );
            let session = state.mux.sessions().next().unwrap().id();
            let now = now_ms();
            state
                .mux
                .share(account, session, guest, now + 40, now)
                .unwrap();
            state.mux.attach(guest, block).unwrap();
            let takeover = Some(Takeover {
                client: guest,
                token: state.tokens[&guest].current,
            });
            std::thread::sleep(std::time::Duration::from_millis(80));
            let (out, _new_inbox, _) = outbox();
            let again = state.connect(
                out,
                guest_principal,
                Transport::Socket,
                features,
                None,
                takeover,
            );
            assert_eq!(again, guest);
            assert_eq!(state.mux.client(guest).unwrap().attached(), None);
        });
    }

    /// A watcher's share ends on time even when it sends nothing and the
    /// program keeps printing: the next output is not sent to it (C14).
    #[test]
    fn output_after_a_shares_end_does_not_reach_the_watcher() {
        runtime().block_on(async {
            let (shared, account, block, _inbox) = fixture();
            let mut state = shared.borrow_mut();
            state.share_leases(test_owner());
            let guest_principal = Principal::unix(1001, Some("other".into())).unwrap();
            let (out, _guest_inbox, _) = outbox();
            let guest = state.connect(
                out,
                guest_principal,
                Transport::Socket,
                Features::CHECKPOINT_V6,
                None,
                None,
            );
            let session = state.mux.sessions().next().unwrap().id();
            let now = now_ms();
            state
                .mux
                .share(account, session, guest, now + 40, now)
                .unwrap();
            state.mux.attach(guest, block).unwrap();
            state.output(block, b"in time");
            assert!(state.attached(block).contains(&guest));
            std::thread::sleep(std::time::Duration::from_millis(80));
            state.output(block, b"too late");
            assert!(!state.attached(block).contains(&guest));
        });
    }

    /// A listing reads off the server's thread (C08): while the filesystem
    /// stalls, another client is answered, and the stalled one is answered
    /// once the read returns. One more than the gate allows is refused.
    #[test]
    fn a_stalled_listing_holds_up_no_other_client() {
        runtime().block_on(async {
            let (shared, _account, block, _inbox) = fixture();
            let (go, wait) = std::sync::mpsc::channel::<()>();
            let wait = std::sync::Mutex::new(wait);
            shared.borrow_mut().lister = std::sync::Arc::new(move |_, _, _| {
                wait.lock()
                    .map_err(|e| e.to_string())?
                    .recv()
                    .map_err(|e| e.to_string())?;
                Ok("/stalled\nd\tsub".into())
            });
            let features = Features::EVENT_SEQ
                .union(Features::CHECKPOINT_V6)
                .union(Features::BLOCK_CALL)
                .union(Features::DIR_LISTING);
            let (out, mut inbox, _) = outbox();
            let client = shared.borrow_mut().connect(
                out,
                test_owner(),
                Transport::Socket,
                features,
                None,
                None,
            );
            {
                let mut state = shared.borrow_mut();
                state.mux.attach(client, block).unwrap();
                state.mux.acquire_lease(client, block).unwrap();
            }
            let (other, mut others) = reload_client(&shared);
            let call = |req| Message::BlockCall {
                req,
                block,
                method: "terminal.list-dir".into(),
                args: vec![("path".into(), Value::Text("/".into()))],
            };
            let Some(Pending::Reload(done)) = State::request(&shared, client, call(1)) else {
                panic!("the connection must wait for the listing");
            };
            State::request(&shared, other, Message::Sync { req: 2 });
            assert!(matches!(
                reply_to(&mut others, 2).await,
                Message::Done { .. }
            ));
            go.send(()).unwrap();
            let answer = loop {
                let frame = inbox.next().await.expect("a reply");
                let message = rusty_mux_proto::decode(&frame).unwrap().unwrap().0;
                if matches!(
                    message,
                    Message::Text { req: 1, .. } | Message::Failed { req: 1, .. }
                ) {
                    break message;
                }
            };
            assert!(
                matches!(&answer, Message::Text { text, .. } if text.starts_with("/stalled")),
                "{answer:?}"
            );
            done.await.expect("finished");
        });
    }

    /// A watch-only client may read a block but not write its status (C14).
    #[test]
    fn a_watcher_may_not_report_status_or_list_a_directory() {
        runtime().block_on(async {
            let (shared, account, block, _inbox) = fixture();
            let mut state = shared.borrow_mut();
            state.share_leases(test_owner());
            let features = Features::CHECKPOINT_V6
                .union(Features::BLOCK_CALL)
                .union(Features::AGENT_STATUS)
                .union(Features::DIR_LISTING);
            let guest_principal = Principal::unix(1001, Some("other".into())).unwrap();
            let (out, _guest_inbox, _) = outbox();
            let guest = state.connect(
                out,
                guest_principal,
                Transport::Socket,
                features,
                None,
                None,
            );
            let session = state.mux.sessions().next().unwrap().id();
            let now = now_ms();
            state
                .mux
                .share(account, session, guest, now + 60_000, now)
                .unwrap();
            let refused = state
                .block_call(
                    guest,
                    1,
                    block,
                    "terminal.report-status",
                    vec![("state".into(), Value::Text("idle".into()))],
                )
                .err()
                .map(|r| r.reason);
            assert!(
                refused.as_deref().is_some_and(|r| r.contains("lease")),
                "{refused:?}"
            );
            // Nor may it list the host's directories.
            state.mux.attach(guest, block).unwrap();
            let refused = state
                .block_call(guest, 2, block, "terminal.list-dir", Vec::new())
                .err()
                .map(|r| r.reason);
            assert!(
                refused.as_deref().is_some_and(|r| r.contains("lease")),
                "{refused:?}"
            );
        });
    }

    /// On a shared server a guest reads nothing from a block it could not
    /// attach to: block calls take the same check as `attach` (C26, D239).
    #[test]
    fn a_guest_block_call_on_the_accounts_block_is_refused() {
        runtime().block_on(async {
            let (shared, _, block, _inbox) = fixture();
            let mut state = shared.borrow_mut();
            state.share_leases(test_owner());
            let features = Features::CHECKPOINT_V6.union(Features::BLOCK_CALL);
            let (out, _inbox, _) = outbox();
            let account = state.connect(out, test_owner(), Transport::Socket, features, None, None);
            let guest_principal = Principal::unix(1001, Some("other".into())).unwrap();
            let (out, _guest_inbox, _) = outbox();
            let guest = state.connect(
                out,
                guest_principal,
                Transport::Socket,
                features,
                None,
                None,
            );
            for method in [
                "terminal.format",
                "terminal.history",
                "terminal.title",
                "terminal.prompts",
                "terminal.find",
                "terminal.blob-read",
            ] {
                let refused = state
                    .block_call(guest, 1, block, method, Vec::new())
                    .err()
                    .map(|r| r.reason);
                assert!(
                    refused.as_deref().is_some_and(|r| r.contains("principal")),
                    "{method}: {refused:?}"
                );
            }
            let ok = state.block_call(
                account,
                2,
                block,
                "terminal.format",
                vec![("history".into(), Value::Lines(0))],
            );
            assert!(
                ok.is_ok(),
                "the account reads its own block: {:?}",
                ok.err()
            );
        });
    }

    /// Attaches to `block` and returns the client's grid and parser as the
    /// checkpoint leaves them at Ready.
    async fn attached(
        shared: &Shared,
        client: ClientId,
        block: BlockId,
        inbox: &mut Inbox,
    ) -> (Grid, AnsiParser) {
        State::request(shared, client, Message::Attach { req: 78, block });
        let mut receiver = Receiver::default();
        loop {
            match rusty_mux_proto::decode(&inbox.next().await.unwrap())
                .unwrap()
                .unwrap()
                .0
            {
                Message::Checkpoint {
                    offset,
                    total,
                    data,
                    ..
                } => receiver.push(offset, total, &data).unwrap(),
                Message::Ready { .. } => break receiver.finish().unwrap(),
                _ => {}
            }
        }
    }

    /// DECRQM's reply for mode 2027 on a client's copy.
    fn mode_2027(grid: &mut Grid, parser: &mut AnsiParser) -> Vec<u8> {
        parser.advance(grid, b"\x1b[?2027$p");
        parser.take_responses()
    }

    #[test]
    fn a_new_block_starts_in_mode_2027_when_the_config_says_so() {
        runtime().block_on(async {
            for (clustering, reply) in [(false, &b"\x1b[?2027;2$y"[..]), (true, b"\x1b[?2027;1$y")]
            {
                let (shared, client, block, mut inbox) = fixture_with(clustering);
                let (mut grid, mut parser) = attached(&shared, client, block, &mut inbox).await;
                assert_eq!(
                    mode_2027(&mut grid, &mut parser),
                    reply,
                    "clustering {clustering}"
                );
            }
        });
    }

    #[test]
    fn a_clustered_block_attaches_to_the_same_cells() {
        runtime().block_on(async {
            let (shared, client, block, mut inbox) = fixture_with(true);
            // A ZWJ sequence split across the attach point.
            shared.borrow_mut().output(block, "👨".as_bytes());
            let (mut grid, mut parser) = attached(&shared, client, block, &mut inbox).await;
            let rest = "\u{200d}💻".as_bytes();
            shared.borrow_mut().output(block, rest);
            parser.advance(&mut grid, rest);
            let state = shared.borrow();
            let server = &state.blocks[&block].grid;
            assert_eq!(grid.encode_snapshot(), server.encode_snapshot());
            assert_eq!(server.cursor, (2, 0), "one cluster, two columns");
        });
    }

    #[test]
    fn a_program_can_reset_the_configured_mode_2027() {
        runtime().block_on(async {
            let (shared, client, block, mut inbox) = fixture_with(true);
            shared.borrow_mut().output(block, b"\x1b[?2027l");
            let (mut grid, mut parser) = attached(&shared, client, block, &mut inbox).await;
            assert_eq!(mode_2027(&mut grid, &mut parser), b"\x1b[?2027;2$y");
        });
    }

    #[test]
    fn attach_continues_exact_server_state() {
        runtime().block_on(async {
            for (prefix, suffix) in [
                (&b"\x1b[31m"[..], &b"X"[..]),
                (&b"\x1b[?25l"[..], &b"X\x1b[?25$p"[..]),
                (&b"\x1b["[..], &b"31mX"[..]),
                (&b"\xe2\x82"[..], &b"\xac"[..]),
                (&b"\x1b]2;part"[..], &b"ial\x07X"[..]),
                (&b"\x1b(0"[..], &b"qx\x1b(BX"[..]),
                (&b"\x1b[?2004h\x1b[?1h\x1b[?1003h"[..], &b"X"[..]),
                (&b"\x1b[?1049h\x1b[31mA"[..], &b"\x1b[?1049lX"[..]),
            ] {
                let (shared, client, block, mut inbox) = fixture();
                shared.borrow_mut().output(block, prefix);
                State::request(&shared, client, Message::Attach { req: 77, block });
                let mut receiver = Receiver::default();
                let (mut grid, mut parser) = loop {
                    match rusty_mux_proto::decode(&inbox.next().await.unwrap())
                        .unwrap()
                        .unwrap()
                        .0
                    {
                        Message::Checkpoint {
                            offset,
                            total,
                            data,
                            ..
                        } => receiver.push(offset, total, &data).unwrap(),
                        Message::Ready { .. } => break receiver.finish().unwrap(),
                        _ => {}
                    }
                };
                let replies = shared.borrow_mut().output(block, suffix);
                parser.advance(&mut grid, suffix);
                assert_eq!(parser.take_responses(), replies);
                let state = shared.borrow();
                let server = &state.blocks[&block].grid;
                assert_eq!(
                    grid.encode_snapshot(),
                    server.encode_snapshot(),
                    "prefix {prefix:?}"
                );
                assert_eq!(grid.cursor_visible, server.cursor_visible);
                assert_eq!(grid.bracketed_paste, server.bracketed_paste);
                assert_eq!(grid.app_cursor_keys, server.app_cursor_keys);
                assert_eq!(grid.mouse_modes, server.mouse_modes);
                drop(state);
                State::request(&shared, client, Message::CloseBlock { req: 99, block });
            }
        });
    }

    #[test]
    fn legacy_attach_and_encoding_failure_never_send_ready() {
        runtime().block_on(async {
            let (shared, client, block, mut inbox) = fixture();
            for features in [
                Features::NONE,
                Features::REPLAY_SNAPSHOT,
                Features::CHECKPOINT_V1,
                Features::CHECKPOINT_V2,
                Features::CHECKPOINT_V3,
                Features::CHECKPOINT_V4,
                Features::CHECKPOINT_V5,
            ] {
                shared.borrow_mut().features.insert(client, features);
                State::request(&shared, client, Message::Attach { req: 10, block });
            }
            assert_eq!(shared.borrow().mux.client(client).unwrap().attached(), None);
            // Force a frame encoding failure. Subsequent sends (including
            // Ready) must find no client rather than emit an incomplete attach.
            shared.borrow_mut().send(
                client,
                &Message::Snapshot {
                    block,
                    data: vec![0; rusty_mux_proto::MAX_FRAME as usize],
                },
            );
            shared.borrow_mut().send(client, &Message::Ready { block });
            assert!(!shared.borrow().has_client(client));
            let mut failed = false;
            while let Some(frame) = inbox.next().await {
                let message = rusty_mux_proto::decode(&frame).unwrap().unwrap().0;
                assert!(!matches!(
                    message,
                    Message::Ready { .. } | Message::Snapshot { .. }
                ));
                if matches!(message, Message::Failed { req: 10, .. }) {
                    failed = true;
                }
            }
            assert!(failed);
            shared.borrow_mut().mux.close_block(block).unwrap();
            shared.borrow_mut().flush();
        });
    }

    #[test]
    fn invalid_checkpoint_closes_without_chunks_or_ready() {
        runtime().block_on(async {
            let (shared, client, block, mut inbox) = fixture();
            shared
                .borrow_mut()
                .blocks
                .get_mut(&block)
                .unwrap()
                .grid
                .cursor = (usize::MAX, 0);
            State::request(&shared, client, Message::Attach { req: 12, block });
            assert!(!shared.borrow().has_client(client));
            while let Some(frame) = inbox.next().await {
                assert!(!matches!(
                    rusty_mux_proto::decode(&frame).unwrap().unwrap().0,
                    Message::Checkpoint { .. } | Message::Ready { .. }
                ));
            }
            shared.borrow_mut().mux.close_block(block).unwrap();
            shared.borrow_mut().flush();
        });
    }

    #[test]
    fn sustained_output_and_repeated_attach_preserve_normal_history() {
        runtime().block_on(async {
            let (shared, client, block, mut inbox) = fixture();
            // More than the rejected lifetime replay cap; only current Grid
            // state is retained. Fill the normal 10,000-row history as well.
            // Varied text, so the run-encoded checkpoint still spans many chunks.
            let bytes: Vec<u8> = (0..16u32 << 10)
                .map(|i| b'!' + (i * 7 % 94) as u8)
                .collect();
            for _ in 0..320 {
                shared.borrow_mut().output(block, &bytes);
            }
            assert_eq!(shared.borrow().blocks[&block].grid.scrollback_len(), 10_000);
            for req in 1..=3 {
                State::request(&shared, client, Message::Attach { req, block });
                // Continuation output arrives while the checkpoint is still
                // queued: it must follow Ready and apply exactly once.
                shared.borrow_mut().output(block, b"TAIL");
                let mut receiver = Receiver::default();
                let mut chunks = 0;
                let mut declared = 0;
                let (mut grid, mut parser) = loop {
                    let frame = inbox.next().await.unwrap();
                    assert!(frame.len() <= crate::checkpoint::CHUNK_BYTES + 128);
                    match rusty_mux_proto::decode(&frame).unwrap().unwrap().0 {
                        Message::Checkpoint {
                            offset,
                            total,
                            data,
                            ..
                        } => {
                            chunks += 1;
                            declared = total;
                            receiver.push(offset, total, &data).unwrap();
                        }
                        Message::Ready { .. } => break receiver.finish().unwrap(),
                        Message::Output { .. } => panic!("output preceded Ready"),
                        _ => {}
                    }
                };
                assert!(declared > 8 * crate::checkpoint::CHUNK_BYTES as u64);
                assert!(chunks > 8);
                loop {
                    if let Message::Output { data, .. } =
                        rusty_mux_proto::decode(&inbox.next().await.unwrap())
                            .unwrap()
                            .unwrap()
                            .0
                    {
                        assert_eq!(data, b"TAIL");
                        parser.advance(&mut grid, &data);
                        break;
                    }
                }
                assert_eq!(grid.scrollback_len(), 10_000);
                assert_eq!(
                    grid.encode_snapshot(),
                    shared.borrow().blocks[&block].grid.encode_snapshot()
                );
                State::request(&shared, client, Message::Detach { req: req + 10 });
            }
            State::request(&shared, client, Message::CloseBlock { req: 99, block });
        });
    }

    /// Reads until the reply to `req`.
    async fn reply_to(inbox: &mut Inbox, req: u64) -> Message {
        loop {
            let frame = inbox.next().await.expect("a reply");
            let message = rusty_mux_proto::decode(&frame).unwrap().unwrap().0;
            if let Message::Done { req: r, .. } | Message::Failed { req: r, .. } = message
                && r == req
            {
                return message;
            }
        }
    }

    /// A state whose reloads wait for the returned sender's go, and a
    /// `CONFIG_RELOAD` client of it.
    fn stalled_reloads() -> (Shared, ClientId, Inbox, std::sync::mpsc::Sender<()>) {
        let base = Config {
            program: "/bin/sh".into(),
            args: vec![],
            cwd: "/".into(),
            console_host: ConsoleHost::default(),
            state_dir: None,
            protected: Default::default(),
            git_bases: Default::default(),
            park_after: None,
            controls: Default::default(),
            plugins: Default::default(),
            grapheme_clustering: false,
            config_file: Some("/stalled.json".into()),
        };
        let shared = State::shared(base, None);
        let (loader, go) = crate::settings::stalled();
        shared.borrow_mut().loader = loader;
        let (client, inbox) = reload_client(&shared);
        (shared, client, inbox, go)
    }

    fn reload_client(shared: &Shared) -> (ClientId, Inbox) {
        let (out, inbox, _) = outbox();
        let client = shared.borrow_mut().connect(
            out,
            test_owner(),
            Transport::Socket,
            Features::EVENT_SEQ.union(Features::CONFIG_RELOAD),
            None,
            None,
        );
        (client, inbox)
    }

    /// A `LABELS` client of the principal with `uid`.
    fn client_of(shared: &Shared, uid: u32) -> (ClientId, Inbox) {
        let (out, inbox, _) = outbox();
        let principal = Principal::unix(uid, Some(format!("user{uid}"))).expect("valid");
        let client = shared.borrow_mut().connect(
            out,
            principal,
            Transport::Socket,
            Features::LABELS,
            None,
            None,
        );
        (client, inbox)
    }

    /// Asks `asker` to disconnect `target`: `Ok` on Done, else the reason.
    async fn disconnect(
        shared: &Shared,
        asker: &mut (ClientId, Inbox),
        target: ClientId,
        req: u64,
    ) -> Result<(), String> {
        State::request(
            shared,
            asker.0,
            Message::Disconnect {
                req,
                client: target,
            },
        );
        match reply_to(&mut asker.1, req).await {
            Message::Done { .. } => Ok(()),
            Message::Failed { reason, .. } => Err(reason),
            other => panic!("{other:?}"),
        }
    }

    /// Arc 1 (D161, D164): on a server several principals share, a client
    /// may disconnect its own principal's connections and those attached to
    /// a session it created; the server's own account may disconnect any.
    #[test]
    fn only_a_session_creator_its_own_principal_or_the_server_disconnects() {
        runtime().block_on(async {
            let (shared, ..) = stalled_reloads();
            shared.borrow_mut().serve_as(test_owner());
            let mut alice = client_of(&shared, 1001);
            let bob = client_of(&shared, 1002);
            let carol = client_of(&shared, 1003);
            let mut carol_too = client_of(&shared, 1003);
            let mut server = client_of(&shared, 1000);

            State::request(
                &shared,
                alice.0,
                Message::CreateSession {
                    req: 1,
                    name: "a".into(),
                },
            );
            assert!(matches!(
                reply_to(&mut alice.1, 1).await,
                Message::Done { .. }
            ));
            {
                let mut state = shared.borrow_mut();
                let session = state.mux.sessions().next().expect("a session").id();
                let window = state.mux.create_window(session, "w").expect("window");
                let size = Size::new(80, 24).expect("size");
                let block = state.mux.create_block(window, size).expect("block");
                state.mux.attach(bob.0, block).expect("attach");
            }

            let refused = disconnect(&shared, &mut alice, carol.0, 2).await;
            assert!(refused.is_err_and(|r| r.contains("another account")));
            assert_eq!(disconnect(&shared, &mut alice, bob.0, 3).await, Ok(()));
            assert_eq!(
                disconnect(&shared, &mut carol_too, carol.0, 4).await,
                Ok(())
            );
            let refused = disconnect(&shared, &mut carol_too, alice.0, 5).await;
            assert!(refused.is_err_and(|r| r.contains("another account")));
            assert_eq!(disconnect(&shared, &mut server, alice.0, 6).await, Ok(()));
        });
    }

    /// A `SHUTDOWN` client of `principal`.
    fn shutdown_client(shared: &Shared, principal: Principal) -> (ClientId, Inbox) {
        let (out, inbox, _) = outbox();
        let client = shared.borrow_mut().connect(
            out,
            principal,
            Transport::Socket,
            Features::SHUTDOWN,
            None,
            None,
        );
        (client, inbox)
    }

    /// D399: only a connection of the server's own account that negotiated
    /// both re-run features supervises re-runs.
    #[test]
    fn only_the_servers_own_account_can_supervise_re_runs() {
        runtime().block_on(async {
            let (shared, ..) = stalled_reloads();
            let both = Features::RERUN_REQUESTS.union(Features::RERUN_SUPERVISOR);
            let connect = |principal: Principal, features: Features| {
                let (out, inbox, _) = outbox();
                let id = shared.borrow_mut().connect(
                    out,
                    principal,
                    Transport::Socket,
                    features,
                    None,
                    None,
                );
                (id, inbox)
            };
            let stranger = Principal::unix(1001, Some("other".into())).expect("valid");
            let (_other, _o) = connect(stranger, both);
            assert_eq!(
                shared.borrow_mut().rerun_supervisor(),
                None,
                "no account yet"
            );
            shared.borrow_mut().serve_as(test_owner());
            assert_eq!(shared.borrow_mut().rerun_supervisor(), None, "a stranger");
            let (half, _h) = connect(test_owner(), Features::RERUN_SUPERVISOR);
            assert_ne!(
                shared.borrow_mut().rerun_supervisor(),
                Some(half),
                "one feature"
            );
            let (own, _w) = connect(test_owner(), both);
            assert_eq!(shared.borrow_mut().rerun_supervisor(), Some(own));
            // A later supervisor, whatever its id, does not take over.
            let others: Vec<_> = (0..8).map(|_| connect(test_owner(), both)).collect();
            assert_eq!(shared.borrow_mut().rerun_supervisor(), Some(own));
            // When the chosen one goes, one of the rest takes its place.
            shared.borrow_mut().clients.remove(&own);
            let next = shared.borrow_mut().rerun_supervisor().expect("one left");
            assert_ne!(next, own);
            assert!(others.iter().any(|(id, _)| *id == next));
            assert_eq!(
                shared.borrow_mut().rerun_supervisor(),
                Some(next),
                "and stays"
            );
        });
    }

    /// C36b: only the server's own account may stop it, once; anyone else
    /// is refused and the stop does not start.
    #[test]
    fn only_the_servers_own_account_stops_it_and_only_once() {
        runtime().block_on(async {
            let (shared, ..) = stalled_reloads();
            shared.borrow_mut().serve_as(test_owner());
            let requested = shared.borrow_mut().stop_on_request();
            let stranger = Principal::unix(1001, Some("other".into())).expect("valid");
            let (other, mut others) = shutdown_client(&shared, stranger);
            let (owner, mut owners) = shutdown_client(&shared, test_owner());

            State::request(&shared, other, Message::Shutdown { req: 1 });
            let refused = reply_to(&mut others, 1).await;
            assert!(
                matches!(&refused, Message::Failed { reason, .. } if reason.contains("only")),
                "{refused:?}"
            );
            assert!(
                shared.borrow().shutdown.is_some(),
                "a refusal starts no stop"
            );

            State::request(&shared, owner, Message::Shutdown { req: 2 });
            assert!(matches!(
                reply_to(&mut owners, 2).await,
                Message::Done { .. }
            ));
            assert_eq!(requested.await, Ok(()), "the owner's request starts it");

            State::request(&shared, owner, Message::Shutdown { req: 3 });
            let again = reply_to(&mut owners, 3).await;
            assert!(matches!(again, Message::Failed { .. }), "{again:?}");
        });
    }

    /// A reload reads off the server's thread: while the file stalls,
    /// another client is answered, its reload is refused rather than
    /// queued, and the stalled one lands, announced, once the read returns.
    #[test]
    fn a_stalled_reload_holds_up_no_other_client_and_only_one_runs() {
        runtime().block_on(async {
            let (shared, client, mut inbox, go) = stalled_reloads();
            let (other, mut others) = reload_client(&shared);
            let pending = State::request(&shared, client, Message::ReloadConfig { req: 1 });
            let Some(Pending::Reload(mut done)) = pending else {
                panic!("the connection must wait for the reload");
            };
            State::request(&shared, other, Message::ReloadConfig { req: 2 });
            let second = reply_to(&mut others, 2).await;
            assert!(
                matches!(&second, Message::Failed { reason, .. } if reason.contains("still reading")),
                "{second:?}"
            );
            State::request(&shared, other, Message::Sync { req: 3 });
            assert!(matches!(reply_to(&mut others, 3).await, Message::Done { .. }));
            assert_eq!(shared.borrow().config.cwd, "/");
            let early = rusty_tokio::time::timeout(Duration::from_millis(50), &mut done).await;
            assert!(early.is_err(), "the reload finished before its read");

            go.send(()).unwrap();
            assert!(matches!(reply_to(&mut inbox, 1).await, Message::Done { .. }));
            done.await.expect("finished");
            let frame = inbox.next().await.expect("the event");
            assert!(matches!(
                rusty_mux_proto::decode(&frame).unwrap().unwrap().0,
                Message::Event {
                    event: Event::ConfigReloaded,
                    ..
                }
            ));
            assert_eq!(shared.borrow().config.cwd, "/tmp");
            assert!(!shared.borrow().reloading);
        });
    }

    /// A read that never returns does not keep the server from stopping:
    /// its thread is never joined.
    #[test]
    fn a_stalled_reload_does_not_hold_up_a_stop() {
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            runtime().block_on(async {
                let (shared, client, _inbox, go) = stalled_reloads();
                State::request(&shared, client, Message::ReloadConfig { req: 1 });
                let hosts = shared.borrow_mut().stop();
                assert!(hosts.shut_down(pty::SHUTDOWN).await);
                // Kept alive, so the read never gets its cue.
                std::mem::forget(go);
            });
            done_tx.send(()).unwrap();
        });
        done_rx
            .recv_timeout(Duration::from_secs(10))
            .expect("the runtime ended while the read stalled");
    }

    #[test]
    fn a_block_being_reaped_refuses_attach_and_may_still_be_closed() {
        runtime().block_on(async {
            let (shared, client, block, mut inbox) = fixture();
            let process = shared.borrow_mut().hang_up(block).expect("program");
            State::request(&shared, client, Message::Attach { req: 7, block });
            let reply = reply_to(&mut inbox, 7).await;
            assert!(
                matches!(&reply, Message::Failed { reason, .. } if reason.contains("closing")),
                "{reply:?}"
            );
            assert_eq!(shared.borrow().mux.client(client).unwrap().attached(), None);

            // A client closes it before the reap ends: no exit is announced.
            State::request(&shared, client, Message::CloseBlock { req: 8, block });
            assert!(shared.borrow().mux.block(block).is_none());
            let before = shared.borrow().history.cursor();
            shared.borrow_mut().exited(block, Some(ExitStatus::Code(0)));
            assert_eq!(shared.borrow().history.cursor(), before);
            drop(process);
        });
    }

    #[test]
    fn an_exit_is_announced_before_the_close() {
        runtime().block_on(async {
            let (shared, _, block, _inbox) = fixture();
            shared.borrow_mut().flush();
            let process = shared.borrow_mut().hang_up(block).expect("program");
            let before = shared.borrow().history.cursor();
            shared.borrow_mut().exited(block, Some(ExitStatus::Code(3)));
            let state = shared.borrow();
            let events: Vec<&Event> = state
                .history
                .since(before)
                .expect("held")
                .map(|(_, e)| e)
                .collect();
            assert_eq!(
                events.first(),
                Some(&&Event::ProgramExited {
                    block,
                    status: ExitStatus::Code(3)
                })
            );
            // Then the close, and the window's layout without the block.
            assert_eq!(events.get(1), Some(&&Event::BlockClosed { block }));
            drop(state);
            drop(process);
        });
    }

    #[test]
    fn a_status_query_is_answered_in_order_with_other_replies() {
        runtime().block_on(async {
            let (shared, client, block, _inbox) = fixture();
            let replies = shared
                .borrow_mut()
                .output(block, b"\x1b]7501;?\x1b\\\x1b[c");
            assert!(
                replies.starts_with(b"\x1b]7501;?\x1b\\\x1b["),
                "{replies:?}"
            );
            assert!(
                shared.borrow().blocks[&block]
                    .status
                    .shown()
                    .bodies()
                    .is_empty()
            );
            State::request(&shared, client, Message::CloseBlock { req: 99, block });
        });
    }

    #[test]
    fn dimensions_fail_before_mutation() {
        runtime().block_on(async {
            let (shared, client, block, _inbox) = fixture();
            let window = shared.borrow().mux.block(block).unwrap().window();
            shared.borrow_mut().mux.attach(client, block).unwrap();
            shared
                .borrow_mut()
                .mux
                .acquire_lease(client, block)
                .unwrap();
            for (cols, rows) in [(4097, 1), (1, 4097), (65535, 65535), (257, 256), (500, 100)] {
                let size = Size::new(cols, rows).unwrap();
                let mut state = shared.borrow_mut();
                assert!(
                    state
                        .create_block(
                            &shared,
                            client,
                            window,
                            size,
                            &Launch::default(),
                            Vec::new(),
                            None
                        )
                        .is_err()
                );
                assert!(state.resize(client, block, size).is_err());
                assert_eq!(state.blocks.len(), 1);
                assert_eq!(state.blocks[&block].grid.cols, 80);
                assert_eq!(
                    state.mux.block(block).unwrap().size(),
                    Size::new(80, 24).unwrap()
                );
            }
            shared.borrow_mut().mux.detach(client).unwrap();
            State::request(&shared, client, Message::CloseBlock { req: 99, block });
        });
    }

    #[test]
    fn an_orphan_expires_only_by_its_own_connection() {
        runtime().block_on(async {
            let shared = State::shared(
                Config {
                    program: "/bin/sh".into(),
                    args: vec![],
                    cwd: "/".into(),
                    console_host: ConsoleHost::default(),
                    state_dir: None,
                    protected: Default::default(),
                    git_bases: Default::default(),
                    park_after: None,
                    controls: Default::default(),
                    plugins: Default::default(),
                    grapheme_clustering: false,
                    config_file: None,
                },
                None,
            );
            let mut state = shared.borrow_mut();
            let (out, _inbox, cancel) = outbox();
            let client = state.connect(
                out,
                test_owner(),
                Transport::Socket,
                Features::TAKEOVER,
                None,
                None,
            );
            assert_eq!(
                state.disconnect(client, &cancel),
                Kept::Orphan,
                "kept for a reconnect"
            );
            assert!(state.mux.client(client).is_some());

            // A later connection's expiry is not this one's.
            let (_, _, other) = outbox();
            state.expire(client, &other);
            assert!(state.mux.client(client).is_some());
            state.expire(client, &cancel);
            assert!(
                state.mux.client(client).is_none(),
                "dropped after the grace"
            );

            let (out, _inbox, cancel) = outbox();
            let plain = state.connect(
                out,
                test_owner(),
                Transport::Socket,
                Features::NONE,
                None,
                None,
            );
            assert_eq!(
                state.disconnect(plain, &cancel),
                Kept::Gone,
                "no token, no grace"
            );
            assert!(state.mux.client(plain).is_none());
        });
    }

    #[test]
    fn a_reply_over_the_limit_is_refused_whole() {
        let text = |req, len| Message::Text {
            req,
            text: "x".repeat(len),
        };
        let half = REPLY_MAX / 2;
        assert!(matches!(
            reply("t", &[text(1, half - 64), text(2, half - 64)]),
            Ok(Outcome::Reply(frames)) if frames.len() == 2
        ));
        let refused = reply("t", &[text(1, half), text(2, half)]);
        assert!(matches!(refused, Err(why) if why.reason.contains("exceeds")));
    }

    /// A read-only block whose 2-row grid keeps no scrollback, so every
    /// line that scrolls off spills, as a revived one's does.
    fn spilling_block() -> BlockRt {
        let mut grid = Grid::new(10, 2);
        grid.set_scrollback_max(0);
        grid.spill_evicted(true);
        let started = Started {
            shell: true,
            read_only: true,
            program: "sh".into(),
            args: vec![],
            cwd: "/".into(),
            workspace: Default::default(),
        };
        BlockRt::read_only(grid, AnsiParser::new(), started)
    }

    /// Prints `n` lines into `rt`'s grid, as `output` does.
    fn print(rt: &mut BlockRt, block: BlockId, n: usize) {
        for i in 0..n {
            rt.parser
                .advance(&mut rt.grid, format!("line {i}\r\n").as_bytes());
            rt.spill(block);
        }
    }

    /// A spool directory, gone before anything is written to it.
    fn vanished_spool(name: &str) -> Spool {
        let dir = std::env::temp_dir().join(format!("rusty-mux-{name}-{}", std::process::id()));
        let spool = Spool::open(dir.clone()).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        spool
    }

    #[test]
    fn a_spool_that_cannot_open_stops_the_grid_collecting_lines() {
        let block = BlockId::from_uuid(Uuid::nil());
        let mut rt = spilling_block();
        rt.parser.advance(&mut rt.grid, b"a\r\nb\r\nc\r\n");
        rt.keep_history(block, Err(io::Error::other("no room")));
        print(&mut rt, block, 50);
        assert!(rt.spool.is_none());
        assert!(rt.grid.take_spilled().is_empty(), "nothing queued");
        assert_eq!(rt.grid.line_text(0).as_deref(), Some("line 49"));
    }

    #[test]
    fn a_spool_that_fails_to_write_is_dropped_and_collects_nothing_more() {
        let block = BlockId::from_uuid(Uuid::nil());
        // The lines a restore's marker pushed out fail to write.
        let mut rt = spilling_block();
        rt.parser.advance(&mut rt.grid, b"a\r\nb\r\nc\r\n");
        rt.keep_history(block, Ok(vanished_spool("pending")));
        assert!(rt.spool.is_none());
        print(&mut rt, block, 50);
        assert!(rt.grid.take_spilled().is_empty(), "nothing queued");
        // Or later output does.
        let mut rt = spilling_block();
        rt.keep_history(block, Ok(vanished_spool("later")));
        assert!(rt.spool.is_some(), "nothing to write yet");
        print(&mut rt, block, 50);
        assert!(rt.spool.is_none());
        assert!(rt.grid.take_spilled().is_empty(), "nothing queued");
        assert_eq!(rt.grid.line_text(0).as_deref(), Some("line 49"));
    }

    /// Every line `text` leaves a grid `cols` wide, spilled: a 2-row grid
    /// keeping no scrollback, the cursor's row pushed off at the end.
    fn spilled(cols: usize, text: &str) -> Vec<Vec<u8>> {
        let mut grid = Grid::new(cols, 2);
        grid.set_scrollback_max(0);
        grid.spill_evicted(true);
        let mut parser = AnsiParser::new();
        parser.advance(&mut grid, text.as_bytes());
        parser.advance(&mut grid, b"\r\n\r\n");
        grid.take_spilled()
    }

    fn capture(unwrap: bool, trim: bool, vt: bool) -> terminal::Capture {
        terminal::Capture {
            history: u32::MAX,
            trim,
            unwrap,
            vt,
        }
    }

    #[test]
    fn history_unwraps_narrow_rows_beside_a_wide_one_without_padding() {
        // `abcd` wraps into `ef` at 4 columns; an unrelated row is 400 wide.
        let mut read = spilled(4, "\x1b[31mabcdef\x1b[0m");
        read.extend(spilled(400, &"w".repeat(400)));
        let wide = "w".repeat(400);
        let text = |c| format_history(&read, &Grid::new(1, 1), c, REPLY_MAX).unwrap();
        let plain = text(capture(true, true, false));
        assert_eq!(plain.lines().collect::<Vec<_>>(), ["abcdef", wide.as_str()]);
        let rows = text(capture(false, true, false));
        assert_eq!(
            rows.lines().collect::<Vec<_>>(),
            ["abcd", "ef", wide.as_str()]
        );
        let vt = text(capture(true, true, true));
        let first = vt.lines().next().unwrap();
        assert!(
            first.contains("abcdef") && first.contains("\x1b[0m"),
            "{first:?}"
        );
        assert!(!first.contains("  "), "no padding: {first:?}");
        // Without trim the blank rows the cursor left stay.
        let untrimmed = text(capture(true, false, false));
        assert!(untrimmed.starts_with("abcdef\n"), "{untrimmed:?}");
    }

    #[test]
    fn a_long_wrapped_history_run_is_refused_before_it_is_built() {
        // One logical line of 2,000 cells, wrapped every 20.
        let read = spilled(20, &"x".repeat(2_000));
        let fresh = Grid::new(1, 1);
        assert!(format_history(&read, &fresh, capture(true, true, false), 4_000).is_ok());
        let refused = format_history(&read, &fresh, capture(true, true, false), 500).unwrap_err();
        assert!(refused.reason.contains("exceeds 500"), "{}", refused.reason);
        // Row by row, the reply is the same 2,099 bytes.
        assert!(format_history(&read, &fresh, capture(false, true, false), 500).is_err());
        assert!(format_history(&read, &fresh, capture(false, true, false), 2_200).is_ok());
    }

    #[test]
    fn a_styled_wrapped_history_run_is_refused_while_it_is_written() {
        // 200 cells changing colour every cell: few enough cells to pass the
        // run's bound, far too many SGR bytes for the limit.
        let styled: String = (0..200).map(|i| format!("\x1b[3{}mx", 1 + i % 2)).collect();
        let read = spilled(20, &styled);
        let fresh = Grid::new(1, 1);
        let vt = capture(true, true, true);
        assert!(format_history(&read, &fresh, capture(true, true, false), 300).is_ok());
        let refused = format_history(&read, &fresh, vt, 300).unwrap_err();
        assert!(refused.reason.contains("exceeds 300"), "{}", refused.reason);
        assert!(format_history(&read, &fresh, vt, REPLY_MAX).is_ok());
    }

    #[test]
    fn history_shows_the_blocks_themed_default_colours() {
        let mut grid = Grid::new(10, 2);
        grid.set_scrollback_max(0);
        grid.spill_evicted(true);
        let mut parser = AnsiParser::new();
        // OSC 11 themes the default background; the text keeps the default.
        parser.advance(&mut grid, b"\x1b]11;rgb:12/34/56\x1b\\plain\r\n\r\n\r\n");
        let read = grid.take_spilled();
        let vt = capture(false, true, true);
        let themed = format_history(&read, &grid, vt, REPLY_MAX).unwrap();
        assert!(
            themed.starts_with("\x1b[0;48;2;18;52;86mplain"),
            "{themed:?}"
        );
        let fresh = format_history(&read, &Grid::new(1, 1), vt, REPLY_MAX).unwrap();
        assert!(fresh.starts_with("\x1b[0mplain"), "{fresh:?}");
    }

    #[test]
    fn themed_history_reads_as_the_block_showed_it_blanks_included() {
        // OSC 10 and 11 theme the defaults; a themed blank row sits between
        // text rows, and one row has a colour of its own.
        let input: &[u8] = b"\x1b]10;rgb:aa/bb/cc\x1b\\\x1b]11;rgb:12/34/56\x1b\\\
            top\r\n\x1b[2K\r\n\x1b[31mred\x1b[0m\r\nend\r\n\r\n\r\n";
        let mut spilling = Grid::new(10, 2);
        spilling.set_scrollback_max(0);
        spilling.spill_evicted(true);
        let mut twin = Grid::new(10, 2);
        for grid in [&mut spilling, &mut twin] {
            AnsiParser::new().advance(grid, input);
        }
        let read = spilling.take_spilled();
        assert_eq!(read.len(), 5);
        for (trim, vt) in [(false, false), (false, true), (true, false), (true, true)] {
            let c = capture(false, trim, vt);
            let history = format_history(&read, &spilling, c, REPLY_MAX).unwrap();
            // The twin kept the same rows in its scrollback, the screen after.
            let live = terminal::format(&twin, c, REPLY_MAX).unwrap();
            let rows = |t: &str| t.lines().take(4).map(str::to_owned).collect::<Vec<_>>();
            assert_eq!(rows(&history), rows(&live), "trim {trim}, vt {vt}");
        }
        let vt = format_history(&read, &spilling, capture(false, true, true), REPLY_MAX).unwrap();
        let blank = vt.lines().nth(1).unwrap();
        assert!(blank.contains("48;2;18;52;86"), "themed blank kept: {vt:?}");
    }

    #[test]
    fn a_narrow_last_history_row_is_not_widened_under_a_theme() {
        // OSC 10/11 theme the defaults. A 400-column row, a themed blank row
        // 4 wide, then a 4-column row, the last spilled.
        let theme = "\x1b]10;rgb:aa/bb/cc\x1b\\\x1b]11;rgb:12/34/56\x1b\\";
        let mut read = spilled(400, &format!("{theme}{}", "w".repeat(400)));
        read.extend(spilled(4, &format!("{theme}\x1b[2K\r\nab")));
        let mut like = Grid::new(4, 2);
        AnsiParser::new().advance(&mut like, theme.as_bytes());
        for trim in [false, true] {
            let c = capture(false, trim, true);
            let vt = format_history(&read, &like, c, REPLY_MAX).unwrap();
            let rows: Vec<&str> = vt.lines().collect();
            assert_eq!(rows.len(), 3, "trim {trim}: {vt:?}");
            // Each row at its own width: themed blanks are cells, not padding.
            assert_eq!(
                rows[1].matches(' ').count(),
                4,
                "themed blank: {:?}",
                rows[1]
            );
            assert!(rows[2].ends_with("ab  \x1b[0m"), "last row: {:?}", rows[2]);
        }
        let plain = format_history(&read, &like, capture(false, true, false), REPLY_MAX).unwrap();
        assert_eq!(plain.lines().last(), Some("ab"));
    }
}

#[cfg(test)]
mod offered {
    use super::*;

    /// Every feature offered has words for the older-server notice (C36a),
    /// so a new bit can't drop out of it.
    #[test]
    fn every_offered_feature_is_named() {
        for bit in 0..64 {
            let feature = Features::from_bits(1 << bit);
            if OFFERED.contains(feature) {
                assert_eq!(feature.names().len(), 1, "bit {bit} has no name");
            }
        }
    }
}

#[cfg(test)]
mod tailscale_status {
    use super::*;

    fn event() -> Event {
        Event::TailscaleStatusChanged {
            state: rusty_mux_core::TailscaleState::Running,
            node: Some("box.t.ts.net".into()),
        }
    }

    /// Only a tailnet connection that negotiated the bit is told where the
    /// node stands (D265): not a local one, and not a tailnet one without it.
    #[test]
    fn only_a_tailnet_connection_with_the_bit_receives_it() {
        let local = test_owner();
        let tailnet = Principal::new("ts:carol@example.com", "").expect("valid");
        let node = Principal::new("ts-node:box.t.ts.net", "").expect("valid");
        let bit = Features::TAILSCALE_STATUS;
        assert!(receives(bit, &tailnet, &event()));
        assert!(receives(bit, &node, &event()));
        assert!(!receives(bit, &local, &event()), "a local client got it");
        assert!(!receives(Features::NONE, &tailnet, &event()));
    }
}

//! The messages and their field layouts.

use rusty_mux_core::{
    Axis, BlockId, ClientId, EntityId, Event, ExitStatus, Float, FloatRect, InputMode, Layout,
    Principal, Progress, Selection, SessionId, Share, Side, Size, TailscaleState, Toward,
    Transport, WindowId, floats_text, parse_floats,
};
use rusty_uuid::Uuid;
use rusty_wire::{Reader, Writer};

use crate::field::{In, Out};
use crate::schema::Value;
use crate::{Error, args, varint};

/// The most bytes one [`Message::ForwardData`] carries (C81).
pub const FORWARD_CHUNK: usize = 16 << 10;
/// The bytes of a forward's data a sender may have unacknowledged, per
/// direction (C81).
pub const FORWARD_WINDOW: usize = 256 << 10;
/// The most bytes a clipboard answer (`ClipboardReply`) carries (C38's OSC 52 limit).
pub const MAX_CLIPBOARD: usize = 1 << 20;
/// The most bytes of a `SetActions` name list the decoder splits: 128 names
/// of 64 bytes and their separators (C44, D422). More is refused before
/// any entry is allocated.
pub const ACTIONS_WIRE_MAX: usize = 128 * 65;

/// Optional protocol capabilities. Each peer sends its own; the session uses
/// the intersection. Continuation checkpoints require explicit opt-in.
///
/// Two words: the first fills up at bit 63, so later features take the
/// second, which rides in its own field (D511). A peer without the field
/// has none of them, and the word is left off the wire while it is empty,
/// so a frame without any second-word feature is what it always was.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Features {
    lo: u64,
    hi: u64,
}

impl Features {
    pub const NONE: Self = Self { lo: 0, hi: 0 };

    /// Reserved: rejected experimental RMRP replay capability.
    pub const REPLAY_SNAPSHOT: Self = Self::lo(1);

    /// Reserved: incomplete RTCP v1 checkpoint capability.
    pub const CHECKPOINT_V1: Self = Self::lo(1 << 1);

    /// Reserved: superseded fixed-width RTCP v2 checkpoint capability.
    pub const CHECKPOINT_V2: Self = Self::lo(1 << 2);

    /// Reserved: superseded RTCP v3 checkpoint capability (colours without
    /// default/explicit provenance).
    pub const CHECKPOINT_V3: Self = Self::lo(1 << 3);

    /// Numbered events and resuming the stream after a reconnect: a
    /// [`Cursor`] in Hello and Welcome, and `seq` on every event.
    pub const EVENT_SEQ: Self = Self::lo(1 << 4);

    /// [`Message::Sync`], a request that changes nothing.
    pub const SYNC: Self = Self::lo(1 << 5);

    /// [`Message::List`], which reads the server's state without changing
    /// it.
    pub const INSPECT: Self = Self::lo(1 << 6);
    /// [`Message::BlockCall`], answered with [`Message::Text`], or, for a
    /// method that writes to the block, only if it fails.
    pub const BLOCK_CALL: Self = Self::lo(1 << 7);
    /// [`Event::BlockStatus`] events. A client without it never receives
    /// one, so its event numbers skip them.
    pub const STATUS: Self = Self::lo(1 << 8);
    /// [`Event::PwdChanged`] and [`Event::TitleChanged`] events, likewise
    /// skipped for a client without it.
    pub const TERMINAL_EVENTS: Self = Self::lo(1 << 9);
    /// [`Event::ProgramExited`], [`Event::Bell`], [`Event::ProgressChanged`]
    /// and [`Event::Notification`] events, likewise skipped for a client
    /// without it.
    pub const PROGRAM_EVENTS: Self = Self::lo(1 << 10);
    /// [`Message::CreateBlock`]'s [`Launch`]: the program and working
    /// directory of the new block. A server without it ignores them and
    /// starts its default program, so a client must not send them then.
    pub const LAUNCH: Self = Self::lo(1 << 11);
    /// [`Event::ProcessChanged`] events, skipped for a client without it
    /// as the other optional kinds are.
    pub const PROCESS: Self = Self::lo(1 << 12);
    /// `terminal.format`'s `trim`, `unwrap` and `vt` options. A server
    /// without it refuses them as unknown parameters.
    pub const CAPTURE: Self = Self::lo(1 << 13);
    /// Names for every kind: [`Message::Rename`] and the `*Renamed`
    /// events (skipped for a client without it); clients in the reply to
    /// [`Message::List`]; and [`Message::Disconnect`].
    pub const LABELS: Self = Self::lo(1 << 14);
    /// Window layouts: [`Message::Split`], [`Message::Zoom`],
    /// [`Message::Unzoom`] and [`Event::LayoutChanged`] (skipped for a
    /// client without it). A window entry carries its layout regardless,
    /// since older decoders skip the fields.
    pub const LAYOUT: Self = Self::lo(1 << 15);

    /// Reserved: superseded RTCP v4 checkpoint capability (no palette tags,
    /// DECSC pen or theme-following status line).
    pub const CHECKPOINT_V4: Self = Self::lo(1 << 16);

    /// Reserved: superseded RTCP v6 checkpoint capability (16-bit cell
    /// flags, no overline).
    pub const CHECKPOINT_V5: Self = Self::lo(1 << 17);

    /// RTCP v6 headless checkpoints (cell colours carry default, palette or
    /// explicit provenance; 32-bit cell flags) transferred in ordered
    /// Checkpoint chunks.
    pub const CHECKPOINT_V6: Self = Self::lo(1 << 18);

    /// A [`Takeover`] token in Welcome, and taking over a client with one in
    /// Hello: a client that reconnects keeps its id, name, attachment and
    /// input lease, and its old connection is closed.
    pub const TAKEOVER: Self = Self::lo(1 << 19);

    /// [`Message::EchoAck`] and [`Message::EchoMode`] on a block's
    /// connection, for a client that predicts the echo of its typing.
    pub const ECHO_ACK: Self = Self::lo(1 << 20);

    /// [`Message::OpenDatagram`] and its [`Message::Datagram`] reply: a
    /// server started with a UDP port hands out associations
    /// (`docs/projects/mux/UDP-TRANSPORT.md`).
    pub const DATAGRAM: Self = Self::lo(1 << 21);

    /// Who each client is: [`Message::Whoami`] and
    /// [`Event::ClientConnectionChanged`] (skipped for a client without
    /// it). A client entry carries its principal and transport regardless,
    /// since older decoders skip the fields.
    pub const IDENTITY: Self = Self::lo(1 << 22);

    /// [`Event::ClipboardWritten`] and [`Event::StatusRemoved`] events,
    /// skipped for a client without it as the other optional kinds are.
    pub const MORE_PROGRAM_EVENTS: Self = Self::lo(1 << 23);

    /// Each session's active window: [`Message::SelectWindow`] and
    /// [`Event::ActiveWindowChanged`] (skipped for a client without it). A
    /// session entry carries its active window regardless, since older
    /// decoders skip the field.
    pub const ACTIVE_WINDOW: Self = Self::lo(1 << 24);

    /// [`Message::ReloadConfig`] and [`Event::ConfigReloaded`] (skipped
    /// for a client without it).
    pub const CONFIG_RELOAD: Self = Self::lo(1 << 25);

    /// The block methods that measure and change a block's terminal:
    /// `terminal.size`, `terminal.reset` and `terminal.set-theme`. They
    /// travel as [`Message::BlockCall`], so from a server the bit only says
    /// it knows them. From a client it also says its copy of a block's
    /// terminal ends a string on CAN without acting on it, as a reset needs:
    /// the server refuses a reset while a client without it is attached.
    pub const TERMINAL_CONTROL: Self = Self::lo(1 << 26);

    /// Editing layouts and the order of windows: [`Message::ResizeSplit`],
    /// [`Message::SwapBlocks`], [`Message::MoveBlock`],
    /// [`Message::DetachBlock`], [`Message::MoveWindow`] and
    /// [`Event::WindowMoved`] (skipped for a client without it). The edits
    /// of a layout are announced by [`Event::LayoutChanged`], whose layout
    /// leaves detached blocks out.
    pub const LAYOUT_EDIT: Self = Self::lo(1 << 27);

    /// Each window's focused block, held by the server:
    /// [`Message::FocusBlock`], [`Message::MoveFocus`] and
    /// [`Event::FocusChanged`] (skipped for a client without it). A window
    /// entry carries its focused block regardless, since older decoders
    /// skip the field.
    pub const FOCUS: Self = Self::lo(1 << 28);

    /// Generated session names: a [`Message::CreateSession`] with an empty
    /// name from a client with this bit gets a name no other session has,
    /// such as `quiet-harbor` ([`rusty_mux_core::is_generated`]). From a
    /// client without it an empty name stays empty, as before.
    pub const SESSION_NAMES: Self = Self::lo(1 << 29);

    /// Naming a session only while its name is generated:
    /// [`Message::NameSession`], refused once somebody chose a name.
    pub const NAME_SESSION: Self = Self::lo(1 << 30);

    /// More block methods on a block's terminal: `terminal.modes` and
    /// `terminal.clear`. They travel as [`Message::BlockCall`], so the bit
    /// only says the server knows them.
    pub const TERMINAL_MORE: Self = Self::lo(1 << 31);

    /// The block method `terminal.shell`. It travels as
    /// [`Message::BlockCall`], so the bit only says the server knows it.
    pub const TERMINAL_SHELL: Self = Self::lo(1 << 32);

    /// The block method `terminal.report-status`, by which an agent's hooks
    /// report its status beside what the program sends with OSC 7501. It
    /// travels as [`Message::BlockCall`] and what it reports reaches
    /// clients as [`Event::BlockStatus`], so the bit only says the server
    /// knows it.
    pub const AGENT_STATUS: Self = Self::lo(1 << 33);

    /// The block method `terminal.history`: lines older than the
    /// scrollback, from the block's spool on disk (C70). It travels as
    /// [`Message::BlockCall`], so the bit only says the server knows it.
    pub const TERMINAL_HISTORY: Self = Self::lo(1 << 34);

    /// Block ownership (C46): [`Launch::own`] makes the launching client
    /// the block's owner, the only client that may rename, close, split,
    /// move or detach it, and a block entry names its [`Ownership`]. A
    /// client without it can't launch an owned block, but is refused on
    /// one all the same.
    pub const OWNERSHIP: Self = Self::lo(1 << 35);

    /// The input gate (C77): [`Launch::input`] makes an owned block's
    /// input the owner's; its owner grants and revokes the lease with
    /// [`Message::GrantLease`] and [`Message::RevokeLease`], announced by
    /// [`Event::GrantChanged`] (skipped for a client without it), and gets
    /// every byte typed into it as [`Message::InputBatch`]. A block entry
    /// carries its input mode regardless, since older decoders skip it.
    pub const INPUT_GATE: Self = Self::lo(1 << 36);

    /// Lease requests (Q26): a client asks an owner-only block's owner for
    /// a grant with [`Message::RequestLease`], and the owner, which must
    /// have negotiated it too, hears it as [`Message::LeaseRequested`]. The
    /// owner alone decides, answering with [`Message::GrantLease`] or not
    /// at all.
    pub const LEASE_REQUESTS: Self = Self::lo(1 << 37);

    /// The block method `terminal.ports` (C80): the TCP ports the block's
    /// programs listen on, as `PORT<TAB>PID<TAB>NAME` lines. It travels as
    /// [`Message::BlockCall`], so the bit only says the server knows it. A
    /// server offers it where it can read the sockets (Linux).
    pub const PORTS: Self = Self::lo(1 << 39);

    /// Port forwards (C81): the input-lease holder of a block opens a
    /// tunnel to a loopback port of the server's host with
    /// [`Message::OpenForward`], and [`Message::ForwardData`],
    /// [`Message::ForwardAck`] and [`Message::CloseForward`] carry it, in
    /// both directions, over the same connection.
    pub const PORT_FORWARD: Self = Self::lo(1 << 40);

    /// A clean stop on request (C36b): [`Message::Shutdown`] has the server
    /// answer, save its state, hang up owned blocks and release its name,
    /// then close every connection. Only the server's own account may ask.
    pub const SHUTDOWN: Self = Self::lo(1 << 38);

    /// Newest-first history (C03): an attach's checkpoint carries only the
    /// screen, and after Ready the older history follows as
    /// [`Message::History`] batches, newest first, between live output.
    pub const BACKGROUND_HISTORY: Self = Self::lo(1 << 41);

    /// Agent launch (C75): [`Launch::env`] gives the program exactly that
    /// environment, and [`Launch::fds`] has it inherit the descriptors the
    /// launching frame passed, at 3, 4, and on. Descriptors travel only
    /// over a Unix socket the client opened itself, on Linux.
    pub const AGENT_LAUNCH: Self = Self::lo(1 << 42);
    /// Hold on exit (C78): [`Launch::hold`] keeps a block once its program
    /// exits, read-only with its screen and scrollback, until it is closed.
    /// A block entry says when its program has exited regardless, since
    /// older decoders skip the field.
    pub const HOLD: Self = Self::lo(1 << 43);

    /// Signal and release (C76): [`Message::SignalBlock`] signals an owned
    /// block's program group, and [`Message::ReleaseBlock`] closes its PTY
    /// and waits for the program without ever killing it. Linux only: only a Linux server offers it.
    pub const SIGNAL_RELEASE: Self = Self::lo(1 << 44);

    /// [`Event::TailscaleStatusChanged`] (C27), skipped for a client
    /// without it: a server on a tailnet says when its node changes state.
    pub const TAILSCALE_STATUS: Self = Self::lo(1 << 45);

    /// Live sharing (C14): [`Message::ShareSession`] and
    /// [`Message::UnshareSession`] give a client watch-only grants on a
    /// session's blocks, announced by [`Event::ShareChanged`] (skipped for
    /// a client without it).
    pub const SHARING: Self = Self::lo(1 << 46);

    /// `terminal.list-dir` (C08): a client's directory browse reads a
    /// directory on the server's host.
    pub const DIR_LISTING: Self = Self::lo(1 << 47);

    /// Clipboard reads (C54): a program's OSC 52 read is asked of the
    /// block's input-lease holder as [`Message::ClipboardRead`], which
    /// answers with [`Message::ClipboardReply`] if its own policy allows.
    /// The server never answers a read for a client, and no clipboard text
    /// goes in an event.
    pub const CLIPBOARD: Self = Self::lo(1 << 48);

    /// Sessions across client windows (C64): [`Message::ShowSession`] asks
    /// one other client, or every other client, of the same account to show
    /// a session, and each hears it as [`Message::SessionShown`]. A client
    /// entry says whether it can be asked.
    pub const SHOW_SESSION: Self = Self::lo(1 << 51);
    /// Floating layers (C42): [`Message::PlaceFloat`] and
    /// [`Message::StackFloat`] float a block over its window (each needs
    /// [`Features::LAYOUT_EDIT`] too), announced by
    /// [`Event::FloatsChanged`] (skipped for a client without it) and
    /// listed by [`Entry::Floats`]. Bit 49 is another capability's.
    pub const FLOATS: Self = Self::lo(1 << 50);

    /// Who works a block (D336): [`Launch::agent`] names the agent, role and
    /// card a block is launched for, and [`Entry::Agent`] lists them. The
    /// server stores and echoes the three texts and never acts on them.
    pub const AGENT_META: Self = Self::lo(1 << 52);

    /// `terminal.workspace-list` (card #1573, D337): one directory under the
    /// block's launch directory, for the workspace explorer. A block call, so
    /// the bit only says the server knows the method.
    pub const WORKSPACE: Self = Self::lo(1 << 53);

    /// Archiving a block (C84, card #1570): [`Message::ArchiveBlock`] saves
    /// a held block's transcript and outcome under the server's state
    /// directory and closes the block; [`Message::ArchiveList`] and
    /// [`Message::ArchiveShow`] read the records back. Bit 53 is another
    /// capability's.
    pub const ARCHIVE: Self = Self::lo(1 << 54);

    /// The block method `terminal.upload` (C82): a file sent in chunks to a
    /// folder of the server's state directory, answered with its absolute
    /// path. It travels as [`Message::BlockCall`], so the bit only says the
    /// server knows it.
    pub const UPLOAD: Self = Self::lo(1 << 55);

    /// The block method `terminal.download` (C83): a file of the server's
    /// host read a chunk at a time, as base64 text. It travels as
    /// [`Message::BlockCall`], so the bit only says the server knows it.
    pub const DOWNLOAD: Self = Self::lo(1 << 56);

    /// The block methods `terminal.workspace-stat` and
    /// `terminal.workspace-touched` (card #1573, slice 2): what one entry
    /// under the block's launch directory is, and what `git status` says
    /// changed there. They travel as [`Message::BlockCall`], so the bit only
    /// says the server knows them. A server that grants it grants
    /// [`Features::WORKSPACE`] too.
    pub const WORKSPACE_STATUS: Self = Self::lo(1 << 57);

    /// [`Launch::workspace_of`] (card #1573, D377/D378): a new block starts in
    /// the held workspace of an existing block, not in a path the client
    /// names. A server that grants it grants [`Features::WORKSPACE`] too.
    pub const LAUNCH_IN_WORKSPACE: Self = Self::lo(1 << 58);

    /// The block method `terminal.workspace-touched-by` (card #1573, D381):
    /// what differs in the block's own workspace from its `HEAD`, read as
    /// data, with no `git` run on the tree, so it answers for an agent's
    /// block too. It travels as [`Message::BlockCall`], so the bit only says
    /// the server knows it. A server that grants it grants
    /// [`Features::WORKSPACE_STATUS`] and [`Features::WORKSPACE`] too.
    pub const WORKSPACE_ATTRIBUTION: Self = Self::lo(1 << 59);

    /// [`Message::ArchiveReplay`] (C84 slice 2, card #1570): an archived
    /// record reopened, read-only, as a held block of a window. Its own bit,
    /// not [`Features::ARCHIVE`]'s, since servers granting that one predate
    /// the message.
    pub const ARCHIVE_REPLAY: Self = Self::lo(1 << 60);
    /// Client actions (C44): [`Message::SetActions`] tells the server which
    /// named actions this client can run, [`Message::ListActions`] reads
    /// another client's, and [`Message::RunAction`] asks it to run one,
    /// which it hears as [`Message::ActionRun`]. Bits 60 and 61 are other
    /// capabilities'.
    pub const CLIENT_ACTIONS: Self = Self::lo(1 << 62);

    /// The block methods `terminal.prompts` and `terminal.find` (C55): the
    /// rows where the shell's prompts started (OSC 133/633 `A`) and the rows
    /// holding a text, over the block's scrollback and screen. They travel as
    /// [`Message::BlockCall`], so the bit only says the server knows them.
    pub const TERMINAL_FIND: Self = Self::lo(1 << 49);

    /// Kitty image placements in the attach checkpoint (C53 S2, D396): where
    /// each stored image sits on the block's grid, as the checkpoint's
    /// trailing placements section. Without it a checkpoint carries none
    /// and an image shows as its half-block cells.
    pub const IMAGES: Self = Self::lo(1 << 61);

    /// [`Message::ArchiveLabel`] (C84, card #1570, rusty_term D451): a
    /// record's good/bad rating, set or cleared after it was archived, kept
    /// beside the record, which is never rewritten. The last bit of the
    /// word (Q120).
    pub const ARCHIVE_LABEL: Self = Self::lo(1 << 63);

    /// The server's keymap changed: [`Event::KeymapChanged`] after a
    /// config reload that changed the `binds` (C43, D403, D511). The first
    /// feature of the second word.
    pub const KEYMAP: Self = Self::hi(1);

    /// Re-running an agent's block through its owner (D338, card #1635):
    /// `terminal.rerun` on a block with an owner that has negotiated this
    /// is passed on as [`Message::RerunRequested`] instead of refused. The
    /// owner (the orchestrator, through `rusty-mux-ctl own`) decides and
    /// starts the new run; the server starts nothing.
    pub const RERUN_REQUESTS: Self = Self::hi(1 << 3);

    /// Being the supervisor of re-runs (D399):
    /// with [`Features::RERUN_REQUESTS`], a connection of the server's own
    /// account that negotiates this gets [`Message::RerunRequested`] for an
    /// agent's block that has no owner to ask. The supervisor holds no
    /// keys; it only runs a command (`rusty-mux-ctl supervise`).
    pub const RERUN_SUPERVISOR: Self = Self::hi(1 << 4);

    /// The server's recent API calls: [`Message::ApiHistory`] (C67, D570).
    /// Bit 1 of the second word.
    pub const API_HISTORY: Self = Self::hi(2);

    /// Removing a window: [`Message::CloseWindow`] (C65, D595). Bit 2 of the
    /// second word.
    pub const CLOSE_WINDOW: Self = Self::hi(4);

    /// Blocks of a plugin's type (C66, D608): [`Launch::block_type`]. A
    /// server grants it only when it has plugins configured. The process
    /// that serves a type is the owner's, never the client's: a launch names
    /// a type, not a program.
    pub const BLOCK_PLUGINS: Self = Self::hi(1 << 8);

    /// A plugin's events (C66, D612): [`Event::PluginEvent`], event kind 39.
    /// Separate from [`Features::BLOCK_PLUGINS`] because clients that
    /// negotiate that bit already shipped and reject an event kind they do not
    /// know; only a client that asks for this bit is sent one. A server
    /// grants it only when it has plugins configured.
    pub const PLUGIN_EVENTS: Self = Self::hi(1 << 9);

    /// A launch's idempotency key (card #1635, D691): [`Launch::key`], and
    /// [`Entry::LaunchKey`] lists each block's. Bit 10 of the second word.
    pub const LAUNCH_KEY: Self = Self::hi(1 << 10);

    const fn lo(bits: u64) -> Self {
        Self { lo: bits, hi: 0 }
    }

    const fn hi(bits: u64) -> Self {
        Self { lo: 0, hi: bits }
    }

    /// The features of the first word only; the second is empty.
    pub const fn from_bits(bits: u64) -> Self {
        Self::lo(bits)
    }

    /// The first word, as it always went on the wire.
    pub const fn bits(self) -> u64 {
        self.lo
    }

    /// Both words, as they came off the wire.
    pub const fn from_words(lo: u64, hi: u64) -> Self {
        Self { lo, hi }
    }

    /// The second word.
    pub const fn high_bits(self) -> u64 {
        self.hi
    }

    pub const fn union(self, other: Self) -> Self {
        Self {
            lo: self.lo | other.lo,
            hi: self.hi | other.hi,
        }
    }

    /// The features both peers support.
    pub const fn intersection(self, other: Self) -> Self {
        Self {
            lo: self.lo & other.lo,
            hi: self.hi & other.hi,
        }
    }

    pub const fn contains(self, other: Self) -> bool {
        self.lo & other.lo == other.lo && self.hi & other.hi == other.hi
    }

    /// The features in `self` that are not in `other`.
    pub const fn without(self, other: Self) -> Self {
        Self {
            lo: self.lo & !other.lo,
            hi: self.hi & !other.hi,
        }
    }

    /// What each feature in `self` lets a user do, in a few words, for a
    /// client that names what a server lacks (C36). Reserved bits and bits
    /// no name is known for are left out.
    pub fn names(self) -> Vec<&'static str> {
        NAMES
            .iter()
            .filter(|(feature, _)| self.contains(*feature))
            .map(|(_, name)| *name)
            .collect()
    }
}

/// The most bytes of a peer's version kept (C36a).
const MAX_VERSION: usize = 64;

/// A peer's version as sent, if it is at most [`MAX_VERSION`] printable
/// ASCII bytes; anything else is dropped rather than shown, since clients
/// print it to a terminal, and rather than refused, since it is only
/// informational.
fn version_text(raw: &[u8]) -> Option<String> {
    let printable = raw.iter().all(|b| (b' '..=b'~').contains(b));
    (printable && !raw.is_empty() && raw.len() <= MAX_VERSION)
        .then(|| String::from_utf8_lossy(raw).into_owned())
}

/// [`Features::names`]' words, in bit order.
const NAMES: &[(Features, &str)] = &[
    (Features::EVENT_SEQ, "resuming after a reconnect"),
    (Features::SYNC, "sync"),
    (Features::INSPECT, "inspecting sessions"),
    (Features::BLOCK_CALL, "block calls"),
    (Features::STATUS, "block status"),
    (Features::TERMINAL_EVENTS, "terminal events"),
    (Features::PROGRAM_EVENTS, "program events"),
    (Features::LAUNCH, "choosing a block's program and folder"),
    (Features::PROCESS, "foreground programs"),
    (Features::CAPTURE, "capture options"),
    (Features::LABELS, "names"),
    (Features::LAYOUT, "layouts"),
    (Features::CHECKPOINT_V6, "screen checkpoints"),
    (Features::TAKEOVER, "keeping a client across reconnects"),
    (Features::ECHO_ACK, "predictive echo"),
    (Features::DATAGRAM, "UDP transport"),
    (Features::IDENTITY, "client identities"),
    (Features::MORE_PROGRAM_EVENTS, "clipboard events"),
    (Features::ACTIVE_WINDOW, "active windows"),
    (Features::CONFIG_RELOAD, "config reload"),
    (Features::TERMINAL_CONTROL, "terminal reset and resize"),
    (Features::LAYOUT_EDIT, "layout editing"),
    (Features::FOCUS, "shared focus"),
    (Features::SESSION_NAMES, "generated session names"),
    (Features::NAME_SESSION, "naming sessions"),
    (Features::TERMINAL_MORE, "terminal modes and clear"),
    (Features::TERMINAL_SHELL, "shell integration"),
    (Features::AGENT_STATUS, "agent status"),
    (Features::TERMINAL_HISTORY, "history on disk"),
    (Features::OWNERSHIP, "block ownership"),
    (Features::INPUT_GATE, "the input gate"),
    (Features::LEASE_REQUESTS, "lease requests"),
    (Features::SHUTDOWN, "clean stop on request"),
    (Features::BACKGROUND_HISTORY, "background history"),
    (Features::AGENT_LAUNCH, "agent launch"),
    (Features::HOLD, "hold on exit"),
    (Features::SIGNAL_RELEASE, "signal and release"),
    (Features::TAILSCALE_STATUS, "tailscale status"),
    (Features::SHARING, "live sharing"),
    (Features::DIR_LISTING, "directory listing"),
    (Features::CLIPBOARD, "clipboard reads"),
    (Features::SHOW_SESSION, "sessions across windows"),
    (Features::FLOATS, "floating layers"),
    (Features::TERMINAL_FIND, "prompts and find in scrollback"),
    (Features::PORTS, "listening ports of a block"),
    (Features::PORT_FORWARD, "port forwards"),
    (Features::AGENT_META, "agent, role and card on blocks"),
    (Features::WORKSPACE, "workspace explorer"),
    (Features::ARCHIVE, "archive of dismissed blocks"),
    (Features::UPLOAD, "file upload to a block"),
    (Features::DOWNLOAD, "file download from a server"),
    (
        Features::WORKSPACE_STATUS,
        "file status in the workspace explorer",
    ),
    (
        Features::LAUNCH_IN_WORKSPACE,
        "launch in a block's workspace",
    ),
    (
        Features::WORKSPACE_ATTRIBUTION,
        "which block changed a workspace file",
    ),
    (Features::ARCHIVE_REPLAY, "replay of archived blocks"),
    (Features::CLIENT_ACTIONS, "client actions"),
    (Features::IMAGES, "image placements"),
    (Features::ARCHIVE_LABEL, "ratings of archived blocks"),
    (Features::KEYMAP, "keymap change events"),
    (Features::RERUN_REQUESTS, "re-run requests"),
    (Features::RERUN_SUPERVISOR, "re-run supervisor"),
    (Features::LAUNCH_KEY, "launch idempotency key"),
    (Features::API_HISTORY, "recent API calls"),
    (Features::CLOSE_WINDOW, "closing a window"),
    (Features::BLOCK_PLUGINS, "blocks of a plugin's type"),
    (Features::PLUGIN_EVENTS, "plugin events"),
];

/// A position in one server run's event stream: the run's `epoch` and the
/// `seq` of the last event delivered. Sequence numbers start at 1 in each
/// run, so `seq` 0 is the position before the first event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cursor {
    pub epoch: Uuid,
    pub seq: u64,
}

/// An association's 32-byte key. Its `Debug` never shows the bytes, so a
/// message logged whole does not leak it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct DatagramKey(pub [u8; 32]);

impl std::fmt::Debug for DatagramKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("DatagramKey(..)")
    }
}

/// Proof, in a Hello, that this connection continues `client`: the `token`
/// the server last gave that client in its Welcome.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Takeover {
    pub client: ClientId,
    pub token: Uuid,
}

/// What kind of failure a [`Message::Failed`] reports, for callers that act
/// on it. A code this peer does not know decodes as no code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Code {
    /// A session, window or block the request names does not exist.
    NotFound,
    /// The block's type has no method of the requested name.
    MethodNotFound,
    /// A production limit (C23) refused the request: too many blocks or
    /// sessions, or input faster than the server's rate. Trying again later,
    /// or after something closes, may succeed.
    LimitReached,
}

/// Who echoes typed characters on a block's terminal, read from its termios.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Echo {
    /// `ICANON` and `ECHO` on: the line discipline echoes.
    Kernel,
    /// `ICANON` on, `ECHO` off: nothing echoes, as for a password.
    Hidden,
    /// `ICANON` off: the program draws its own echo, if any.
    Program,
    /// No termios to read (Windows ConPTY), the read failed, or a mode this
    /// peer does not know.
    Unknown,
}

/// What a new block runs: the server's default program unless `program`
/// names one, in the server's default directory unless `cwd` names one.
/// Negotiated with [`Features::LAUNCH`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Launch {
    pub program: Option<Program>,
    /// An absolute path; the server refuses a relative one.
    pub cwd: Option<String>,
    /// The launching client owns the block (C46). Negotiated with
    /// [`Features::OWNERSHIP`].
    pub own: bool,
    /// Who may type into an owned block (C77); [`InputMode::OwnerOnly`]
    /// needs `own`. Negotiated with [`Features::INPUT_GATE`].
    pub input: InputMode,
    /// The program's whole environment (C75): nothing is inherited and
    /// the server adds no `RUSTY_MUX_*`, which it refuses here too. `None`
    /// is the server's environment and the block's `RUSTY_MUX_*`.
    /// Negotiated with [`Features::AGENT_LAUNCH`].
    pub env: Option<Vec<(String, String)>>,
    /// How many descriptors the frame carrying this launch passes, which
    /// the program gets at 3, 4, and on (C75). Negotiated with
    /// [`Features::AGENT_LAUNCH`].
    pub fds: u8,
    /// Keep the block, read-only, once its program exits (C78).
    /// Negotiated with [`Features::HOLD`].
    pub hold: bool,
    /// Who works the block (D336). Negotiated with [`Features::AGENT_META`].
    pub agent: Option<AgentMeta>,
    /// Start in the held workspace of this block (D378): the directory the
    /// server holds for it, by handle, so a rename of its path changes
    /// nothing. Excludes `cwd`. Negotiated with
    /// [`Features::LAUNCH_IN_WORKSPACE`]; the server needs the input lease
    /// on that block and refuses an agent's block.
    pub workspace_of: Option<BlockId>,
    /// The block is of this plugin's type (C66, D608), not a terminal: the
    /// server runs the plugin the owner configured under that name. Excludes
    /// `program`, `cwd`, `env`, `fds` and `workspace_of`, which are a
    /// terminal's. Negotiated with [`Features::BLOCK_PLUGINS`].
    pub block_type: Option<String>,
    /// An idempotency key (D691): the server refuses a launch whose key is
    /// already on a block, naming that block, so a launcher that cannot tell
    /// whether its launch happened asks again without a second program.
    /// Printable, at most [`Launch::KEY_MAX`] bytes. Negotiated with
    /// [`Features::LAUNCH_KEY`].
    pub key: Option<String>,
}

impl Launch {
    /// The longest [`Launch::key`], in bytes.
    pub const KEY_MAX: usize = 128;

    /// Whether `key` is non-empty, short and printable.
    pub fn key_is_valid(key: &str) -> bool {
        !key.is_empty() && key.len() <= Self::KEY_MAX && !key.chars().any(unprintable)
    }
}

/// Who works a block, as the launcher names them (D336): the server keeps
/// the texts and echoes them, and never branches on them. There is no
/// project: the session is the project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentMeta {
    pub agent: String,
    pub role: String,
    pub card: String,
}

impl AgentMeta {
    /// The longest each text may be, in bytes.
    pub const MAX_LEN: usize = 128;

    /// Whether every text is non-empty, at most [`Self::MAX_LEN`] bytes and
    /// free of control and invisible formatting characters (bidi overrides
    /// and isolates, zero-width marks), so it prints as written in a header.
    pub fn is_valid(&self) -> bool {
        [&self.agent, &self.role, &self.card]
            .into_iter()
            .all(|t| !t.is_empty() && t.len() <= Self::MAX_LEN && !t.chars().any(unprintable))
    }
}

/// A control character, or one that formats without showing.
fn unprintable(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{200B}'..='\u{200F}'
                | '\u{202A}'..='\u{202E}'
                | '\u{2060}'..='\u{2064}'
                | '\u{2066}'..='\u{2069}'
                | '\u{FEFF}'
        )
}

/// What [`Message::SignalBlock`] may send (C76): a closed set, so no
/// arbitrary numbers. On the wire as its Linux number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockSignal {
    Hup,
    Int,
    Kill,
    Term,
    Cont,
    Stop,
}

impl BlockSignal {
    pub const ALL: [Self; 6] = [
        Self::Hup,
        Self::Int,
        Self::Kill,
        Self::Term,
        Self::Cont,
        Self::Stop,
    ];

    /// Its Linux signal number.
    pub const fn number(self) -> u8 {
        match self {
            Self::Hup => 1,
            Self::Int => 2,
            Self::Kill => 9,
            Self::Term => 15,
            Self::Cont => 18,
            Self::Stop => 19,
        }
    }

    /// Its name without `SIG`, lower case, such as `term`.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Hup => "hup",
            Self::Int => "int",
            Self::Kill => "kill",
            Self::Term => "term",
            Self::Cont => "cont",
            Self::Stop => "stop",
        }
    }

    pub fn from_number(number: u64) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|s| u64::from(s.number()) == number)
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.name() == name)
    }
}

/// Who controls an owned block, in its [`Entry::Block`] (C46).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ownership {
    /// The client that launched it, connected or within its reconnect
    /// grace.
    Client(ClientId),
    /// Its owner is gone for good: nobody may type into it or change it,
    /// and only the owner's principal may close it.
    Orphaned,
}

/// A program to run and its arguments, without the program's own name.
/// The server looks a bare `command` up in its `PATH`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Program {
    pub command: String,
    pub args: Vec<String>,
}

/// One entity in the reply to [`Message::List`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Entry {
    Session {
        session: SessionId,
        name: String,
        /// `None` while it has no windows, or from a server without
        /// [`Features::ACTIVE_WINDOW`].
        active: Option<WindowId>,
        /// The server made up `name` and nobody has renamed the session
        /// since ([`Features::SESSION_NAMES`]); `false` from an older
        /// server.
        generated: bool,
    },
    Window {
        window: WindowId,
        session: SessionId,
        name: String,
        /// `None` while it has no blocks, or from a server without
        /// [`Features::LAYOUT`].
        layout: Option<Layout>,
        zoomed: Option<BlockId>,
        /// `None` while no block is placed, or from a server without
        /// [`Features::FOCUS`].
        focused: Option<BlockId>,
    },
    /// A window's floating blocks (C42), back to front; sent after its
    /// [`Entry::Window`], only while it has some and to a client with
    /// [`Features::FLOATS`].
    Floats {
        window: WindowId,
        floats: Vec<Float>,
    },
    /// Who works a block (D336); sent after its [`Entry::Block`], only for a
    /// block launched with [`Launch::agent`] and to a client with
    /// [`Features::AGENT_META`].
    Agent { block: BlockId, meta: AgentMeta },
    /// The key a block was launched with (D691); sent after its
    /// [`Entry::Block`], only for a block launched with [`Launch::key`] and
    /// to a client with [`Features::LAUNCH_KEY`]. Not kept across a restart.
    LaunchKey { block: BlockId, key: String },
    Block {
        block: BlockId,
        window: WindowId,
        size: Size,
        /// The input lease's holder, if anyone holds it.
        holder: Option<ClientId>,
        /// The title the program last set; empty if it never set one.
        title: String,
        /// Empty until a client names the block.
        name: String,
        /// `None` for a block nobody owns, or from a server without
        /// [`Features::OWNERSHIP`].
        owner: Option<Ownership>,
        /// Who may take its lease; [`InputMode::Open`] from a server
        /// without [`Features::INPUT_GATE`].
        input: InputMode,
        /// Its program has exited, or was not run again after a restart:
        /// the block only shows its last screen (C78). `false` from an
        /// older server.
        exited: bool,
    },
    /// Sent only with [`Features::LABELS`].
    Client {
        client: ClientId,
        name: String,
        /// The block whose output it receives, if any.
        attached: Option<BlockId>,
        /// Who the server verified it to be; `None` from an older server.
        principal: Option<Principal>,
        /// How it is connected; `None` from an older server.
        transport: Option<Transport>,
        /// It can be asked to show a session ([`Features::SHOW_SESSION`]);
        /// `None` from an older server.
        showable: Option<bool>,
    },
}

/// Whom a [`Message::ShowSession`] asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShowTo {
    /// One client.
    Client(ClientId),
    /// Every other client of the sender's account that can show sessions.
    Others,
}

/// One frame's content.
///
/// Requests from a client carry a `req` number that the server echoes in
/// [`Message::Done`] or [`Message::Failed`]. [`Message::Input`] is answered
/// only when it fails, so typing costs no reply traffic.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Message {
    // Client to server.
    Hello {
        features: Features,
        /// With [`Features::EVENT_SEQ`]: the last event this client saw
        /// before reconnecting, to continue from there.
        resume: Option<Cursor>,
        /// With [`Features::TAKEOVER`]: the client this connection continues.
        takeover: Option<Takeover>,
        /// The client's package version, for the server's log and floor
        /// (C36); `None` from an older client.
        version: Option<String>,
        /// With [`Features::IMAGES`]: attach checkpoints without image
        /// pixels, which the client fetches with `terminal.blob-read`
        /// (C53 S2b). An older server ignores it and the Welcome says so.
        /// **No client may send `true` yet:** a lazy client also needs part 2
        /// (live `Output` filter, placement against stubs, server-sent
        /// deletes for evicted images) and part 3 (fetch and fill).
        lazy_images: bool,
    },
    CreateSession {
        req: u64,
        name: String,
    },
    CreateWindow {
        req: u64,
        session: SessionId,
        name: String,
    },
    CreateBlock {
        req: u64,
        window: WindowId,
        size: Size,
        launch: Launch,
    },
    Attach {
        req: u64,
        block: BlockId,
    },
    Detach {
        req: u64,
    },
    AcquireLease {
        req: u64,
        block: BlockId,
    },
    ReleaseLease {
        req: u64,
        block: BlockId,
    },
    Input {
        req: u64,
        block: BlockId,
        data: Vec<u8>,
    },
    Resize {
        req: u64,
        block: BlockId,
        size: Size,
    },
    CloseBlock {
        req: u64,
        block: BlockId,
    },
    /// Changes nothing; its reply means every earlier request on this
    /// connection has been handled. Negotiated with [`Features::SYNC`].
    Sync {
        req: u64,
    },
    /// Asks for a UDP association for this client process. Answered with
    /// [`Message::Datagram`], or [`Message::Failed`] when the server has no
    /// UDP port or no room. Negotiated with [`Features::DATAGRAM`].
    OpenDatagram {
        req: u64,
    },
    /// Every session, window and block, then, with [`Features::LABELS`],
    /// every client. Answered with one [`Message::Entry`] per entity, each
    /// parent before its children, then [`Message::Done`]. Negotiated with [`Features::INSPECT`].
    List {
        req: u64,
    },
    /// The caller's own client: answered with one [`Message::Entry`] for
    /// it, then [`Message::Done`]. Negotiated with [`Features::IDENTITY`].
    Whoami {
        req: u64,
    },
    /// The server's recent API calls, one line each: when, who, which method,
    /// the result and how long it took, never a body (C67). Answered with
    /// [`Message::Text`]. Negotiated with [`Features::API_HISTORY`].
    ApiHistory {
        req: u64,
    },
    /// The block types the server's plugins serve, with each one's methods
    /// and events as the plugin describes them (C66). Answered with
    /// [`Message::Text`]. Negotiated with [`Features::BLOCK_PLUGINS`].
    BlockTypes {
        req: u64,
    },
    /// Runs `method`, one of the methods of the block's type such as
    /// `terminal.format`, with named arguments. Answered with
    /// [`Message::Text`], nothing for a method that writes to the block
    /// (as [`Message::Input`] is), or [`Message::Failed`] with
    /// [`Code::MethodNotFound`] if the type has no such method. Negotiated
    /// with [`Features::BLOCK_CALL`]; [`crate::schema`] lists the methods.
    /// At most [`crate::args::MAX_ARGS`] arguments decode.
    BlockCall {
        req: u64,
        block: BlockId,
        method: String,
        args: Vec<(String, Value)>,
    },
    /// Names any entity, replacing its old name. Negotiated with
    /// [`Features::LABELS`].
    Rename {
        req: u64,
        target: EntityId,
        name: String,
    },
    /// Ends another client's connection, as if it had closed it: it is
    /// detached and loses its leases. It may connect again. Negotiated
    /// with [`Features::LABELS`].
    Disconnect {
        req: u64,
        client: ClientId,
    },
    /// Starts a block beside `block` in its window, splitting its place in
    /// half, and unzooms the window. Answered with the new block's id.
    /// Negotiated with [`Features::LAYOUT`]; `launch` as for
    /// [`Message::CreateBlock`].
    Split {
        req: u64,
        block: BlockId,
        side: Side,
        launch: Launch,
    },
    /// Shows `block` alone over its window. Negotiated with
    /// [`Features::LAYOUT`].
    Zoom {
        req: u64,
        block: BlockId,
    },
    /// Shows every block of `window` again. Negotiated with
    /// [`Features::LAYOUT`].
    Unzoom {
        req: u64,
        window: WindowId,
    },
    /// Makes `window` its session's active window. Negotiated with
    /// [`Features::ACTIVE_WINDOW`].
    SelectWindow {
        req: u64,
        window: WindowId,
    },
    /// Closes `window` and its blocks (D595). Every block in it must be one
    /// the caller may close; otherwise nothing is closed. Negotiated with
    /// [`Features::CLOSE_WINDOW`].
    CloseWindow {
        req: u64,
        window: WindowId,
    },
    /// Has the server read its config file again. Negotiated with
    /// [`Features::CONFIG_RELOAD`].
    ReloadConfig {
        req: u64,
    },
    /// Gives `block` `share` of the innermost split along `axis` that
    /// holds it. Negotiated with [`Features::LAYOUT_EDIT`].
    ResizeSplit {
        req: u64,
        block: BlockId,
        axis: Axis,
        share: Share,
    },
    /// Puts each block where the other was, in their shared window; one
    /// may be detached, and the other then is. Negotiated with
    /// [`Features::LAYOUT_EDIT`].
    SwapBlocks {
        req: u64,
        block: BlockId,
        other: BlockId,
    },
    /// Takes `block` from its place and splits `beside`'s, in the same
    /// window, to put it on `side`, unzooming the window; without `beside`
    /// it fills a window that shows no block. Negotiated with
    /// [`Features::LAYOUT_EDIT`].
    MoveBlock {
        req: u64,
        block: BlockId,
        beside: Option<BlockId>,
        side: Side,
    },
    /// Takes `block` out of its window's layout; it keeps running, listed
    /// in the window. Negotiated with [`Features::LAYOUT_EDIT`].
    DetachBlock {
        req: u64,
        block: BlockId,
    },
    /// Floats `block` over its window on top, or moves and resizes one that
    /// floats; a tiled block leaves the layout. Negotiated with
    /// [`Features::FLOATS`].
    PlaceFloat {
        req: u64,
        block: BlockId,
        at: FloatRect,
    },
    /// Raises a floating `block` over the others, or lowers it under them.
    /// Negotiated with [`Features::FLOATS`].
    StackFloat {
        req: u64,
        block: BlockId,
        top: bool,
    },
    /// Moves `window` to place `index`, from 0, among its session's
    /// windows. Negotiated with [`Features::LAYOUT_EDIT`].
    MoveWindow {
        req: u64,
        window: WindowId,
        index: usize,
    },
    /// Focuses `block` in its window, ending a zoom on another block.
    /// Negotiated with [`Features::FOCUS`].
    FocusBlock {
        req: u64,
        block: BlockId,
    },
    /// Moves `window`'s focus from its focused block toward a side, or to
    /// the next or previous block. Negotiated with [`Features::FOCUS`].
    MoveFocus {
        req: u64,
        window: WindowId,
        toward: Toward,
    },
    /// Renames `session` as [`Message::Rename`] does, but only while its
    /// name is generated; once somebody chose one, refused and the name
    /// stays. The server checks and renames in one step, so of two such
    /// requests only the first can take effect. Negotiated with
    /// [`Features::NAME_SESSION`].
    NameSession {
        req: u64,
        session: SessionId,
        name: String,
    },
    /// Lets `client` take `block`'s input lease until `until`, unix ms on
    /// the server's clock and at most a day ahead; replaces its earlier
    /// grant. Only the block's owner may send it. Negotiated with
    /// [`Features::INPUT_GATE`].
    GrantLease {
        req: u64,
        block: BlockId,
        client: ClientId,
        until: u64,
    },
    /// Ends `client`'s grant on `block` and takes the lease back if it
    /// holds it. Only the block's owner may send it. Negotiated with
    /// [`Features::INPUT_GATE`].
    RevokeLease {
        req: u64,
        block: BlockId,
        client: ClientId,
    },
    /// Shares `session` with `client` until `until`, unix ms on the server's
    /// clock and at most a day ahead (C14): `client` may attach to its
    /// blocks, present and future, and watch, but never takes a lease
    /// without a [`Message::GrantLease`]. Replaces the client's earlier
    /// share. Only a client of the server's account or of the session's
    /// creator may send it, and only a shared server accepts it. Blocks
    /// whose lease the sender may not grant are left out. Negotiated with
    /// [`Features::SHARING`].
    ShareSession {
        req: u64,
        session: SessionId,
        client: ClientId,
        until: u64,
    },
    /// Ends `client`'s share of `session`, and with it every watch it
    /// holds there: it is detached at once. Same senders as
    /// [`Message::ShareSession`]. Negotiated with [`Features::SHARING`].
    UnshareSession {
        req: u64,
        session: SessionId,
        client: ClientId,
    },
    /// Asks the owner of owner-only `block` to grant this client its lease.
    /// Done once the owner has been told, which grants nothing: a grant
    /// shows as [`Event::GrantChanged`]. Refused for the owner itself, for
    /// a block that isn't owner-only, and while the owner can't be told.
    /// Negotiated with [`Features::LEASE_REQUESTS`].
    RequestLease {
        req: u64,
        block: BlockId,
    },
    /// Stops the server cleanly, as SIGTERM or Ctrl+C does. Done comes
    /// first; the connection closes once the stop has finished. Refused
    /// for a client that isn't the server's own account. Negotiated with
    /// [`Features::SHUTDOWN`].
    Shutdown {
        req: u64,
    },
    /// Sends `signal` to the program group of owned `block` (C76). Refused
    /// with `exited` once the program is gone, for anyone but the owner,
    /// and on Windows. Negotiated with [`Features::SIGNAL_RELEASE`].
    SignalBlock {
        req: u64,
        block: BlockId,
        signal: BlockSignal,
    },
    /// Closes owned `block`'s PTY and waits for its program without ever
    /// killing it (C76); the kernel's hang-up is all it gets. A held block
    /// then stays read-only, any other closes once the program exits.
    /// Refused as [`Message::SignalBlock`] is. Negotiated with
    /// [`Features::SIGNAL_RELEASE`].
    ReleaseBlock {
        req: u64,
        block: BlockId,
    },
    /// Answers [`Message::ClipboardRead`] with `data`, the `selection`'s
    /// text, or `None` to deny; a denial writes an empty answer to the
    /// program. Accepted only from the block's lease holder, like input,
    /// and only once for a read it was asked and has not answered.
    /// Negotiated with [`Features::CLIPBOARD`].
    ClipboardReply {
        req: u64,
        block: BlockId,
        selection: Selection,
        data: Option<Vec<u8>>,
    },
    /// Asks `to` to show `session` (C64). Done once it is sent, which
    /// changes nothing on the server: each target hears
    /// [`Message::SessionShown`] and decides for itself. Refused for a
    /// session that doesn't exist, a target of another account or without
    /// [`Features::SHOW_SESSION`], and past the sender's rate limit. Sent
    /// to [`ShowTo::Others`] with nobody eligible, it is still Done.
    /// Negotiated with [`Features::SHOW_SESSION`].
    ShowSession {
        req: u64,
        session: SessionId,
        to: ShowTo,
    },
    /// Opens forward `id` (C81): a tunnel to `127.0.0.1:port` on the
    /// server's host. Done means the forward is accepted; the connection
    /// itself is made after, and a refused one ends with
    /// [`Message::CloseForward`]. `id` is the client's own choice, unused
    /// on this connection. Accepted from the block's input-lease holder
    /// only, like input. Negotiated with [`Features::PORT_FORWARD`].
    OpenForward {
        req: u64,
        block: BlockId,
        port: u16,
        id: u64,
    },
    /// Bytes of forward `id`, at most [`FORWARD_CHUNK`], in either
    /// direction. The receiver gives the sender credit back with
    /// [`Message::ForwardAck`]. Negotiated with [`Features::PORT_FORWARD`].
    ForwardData {
        id: u64,
        data: Vec<u8>,
    },
    /// `n` bytes of forward `id`'s data were consumed, in either direction.
    /// A sender has at most [`FORWARD_WINDOW`] bytes unacknowledged; one
    /// that sends more has its forward closed.
    ForwardAck {
        id: u64,
        n: u32,
    },
    /// Ends forward `id`, in either direction; the server says why, if it
    /// can.
    CloseForward {
        id: u64,
        reason: Option<String>,
    },
    /// Archives a held block, then closes it (C84): its screen, history and
    /// exit status are saved with who and why. Refused while the program
    /// runs. `card`, `label` (such as `good` or `bad`) and `why` are texts
    /// the sender chose, each at most 256 bytes. Done carries nothing; the
    /// record's id is in [`Message::ArchiveList`]. Needs the block's owner,
    /// or the input lease on an open block. Negotiated with
    /// [`Features::ARCHIVE`].
    ArchiveBlock {
        req: u64,
        block: BlockId,
        card: Option<String>,
        label: Option<String>,
        why: Option<String>,
    },
    /// Lists the archived blocks, newest first, one per line as
    /// `ID<TAB>WHEN<TAB>EXIT<TAB>SENSITIVE<TAB>CARD<TAB>LABEL<TAB>RATING` (`WHEN` in unix seconds, `EXIT` as `code:N`, `signal:N` or `unknown`, `SENSITIVE` as `yes` or `no`, `RATING` as `good`, `bad` or `none`, on a server granting [`Features::ARCHIVE_LABEL`]; a reader ignores columns it doesn't know), as
    /// [`Message::Text`]; only those of `card` when it names one. At most
    /// 1000 rows are given; when more remain, a last line `+<TAB>N<TAB>ID`
    /// says how many (`N`) and which row was the last listed (`ID`), to
    /// pass as `before` for the next page: only records older than it.
    ArchiveList {
        req: u64,
        card: Option<String>,
        before: Option<String>,
    },
    /// One archived block as [`Message::Text`]: its record's header lines,
    /// a blank line, then its transcript. `id` is as `ArchiveList` shows.
    ArchiveShow {
        req: u64,
        id: String,
    },
    /// Reopens archived record `id` as a new block of `window`, read-only
    /// and held, as a block whose program has exited (C84 slice 2): its
    /// transcript is the screen and history, its name `replay <id>`. Done
    /// carries the new block's id. Only for a client that may read the
    /// archive ([`Message::ArchiveShow`]). Closing the block leaves the
    /// record. Negotiated with [`Features::ARCHIVE_REPLAY`].
    ArchiveReplay {
        req: u64,
        window: WindowId,
        size: Size,
        id: String,
    },
    /// Rates archived record `id` `good` or `bad`, or clears its rating
    /// with `none` or no rating (C84, rusty_term D451). The rating is kept
    /// beside the record, which is never rewritten; [`Message::ArchiveList`]
    /// and [`Message::ArchiveShow`] report it. Done carries nothing. Only for
    /// a client that may read the archive. Negotiated with
    /// [`Features::ARCHIVE_LABEL`].
    ArchiveLabel {
        req: u64,
        id: String,
        rating: Option<String>,
    },
    /// Tells the server the actions this client can run, replacing any told
    /// before (C44): names of 1 to 64 bytes of `a-z`, `0-9` and `-`, at
    /// most 128, unique. Done once stored; it goes with the client's
    /// connection. Negotiated with [`Features::CLIENT_ACTIONS`].
    SetActions {
        req: u64,
        actions: Vec<String>,
    },
    /// Lists the actions `client` told the server, one name per line, as
    /// [`Message::Text`]. Refused for a client of another account unless
    /// the sender is the server's own account. Negotiated with
    /// [`Features::CLIENT_ACTIONS`].
    ListActions {
        req: u64,
        client: ClientId,
    },
    /// Asks `client` to run `action`, one it listed (C44). Done once it is
    /// sent: the client hears [`Message::ActionRun`] and decides for
    /// itself. Refused for an action the client didn't list, a client of
    /// another account (unless the sender is the server's own account),
    /// the sender itself, and past the sender's rate limit. Negotiated
    /// with [`Features::CLIENT_ACTIONS`].
    RunAction {
        req: u64,
        client: ClientId,
        action: String,
    },
    // Server to client.
    /// With [`Features::EVENT_SEQ`], `cursor` is where this client's event
    /// stream starts: events after it follow, the replayed ones first. It
    /// equals the Hello's `resume` when the server resumed the stream;
    /// otherwise events in between are lost and the client starts afresh.
    Welcome {
        features: Features,
        client: ClientId,
        cursor: Option<Cursor>,
        /// With [`Features::TAKEOVER`]: the secret a later connection
        /// presents to take this client over. Each Welcome replaces it.
        token: Option<Uuid>,
        /// The server's package version, which a client names when the
        /// server lacks features it asked for (C36); `None` from an older
        /// server.
        version: Option<String>,
        /// The server will send this client pixel-free image checkpoints
        /// (asked for in the Hello with [`Features::IMAGES`] granted).
        lazy_images: bool,
    },
    /// The request succeeded; `created` is the new entity's id, if it made one.
    Done {
        req: u64,
        created: Option<Uuid>,
    },
    Failed {
        req: u64,
        reason: String,
        code: Option<Code>,
    },
    /// The reply to [`Message::OpenDatagram`]: the server's UDP `port`,
    /// the association's `id` and its `key`. Only ever sent over a channel
    /// already authenticated and encrypted, such as an SSH forward.
    Datagram {
        req: u64,
        port: u16,
        id: [u8; 8],
        key: DatagramKey,
    },
    /// The reply to [`Message::BlockCall`].
    Text {
        req: u64,
        text: String,
    },
    /// One entity of the reply to [`Message::List`].
    Entry {
        req: u64,
        entry: Entry,
    },
    /// A model change; `seq` is its number with [`Features::EVENT_SEQ`].
    Event {
        seq: Option<u64>,
        event: Event,
    },
    /// Legacy drawable snapshot; not a raw-output continuation checkpoint.
    /// The Phase 1 server uses negotiated Checkpoint chunks for attach.
    Snapshot {
        block: BlockId,
        data: Vec<u8>,
    },
    /// A chunk of RTCP v6, negotiated with CHECKPOINT_V6. Offsets must be
    /// contiguous from zero and total is constant throughout one transfer.
    Checkpoint {
        block: BlockId,
        offset: u64,
        total: u64,
        data: Vec<u8>,
    },
    /// A chunk of one history batch (RTHB, see
    /// `rusty_term_core::checkpoint::encode_split`), negotiated with
    /// BACKGROUND_HISTORY and sent only after Ready. Offsets are contiguous
    /// from zero within the batch and `total` is the batch's size; each
    /// batch starts again from zero. Batches arrive newest first.
    History {
        block: BlockId,
        offset: u64,
        total: u64,
        data: Vec<u8>,
    },
    /// The snapshot is complete; raw output follows.
    Ready {
        block: BlockId,
    },
    /// Raw PTY bytes, teed unparsed to every attached client.
    Output {
        block: BlockId,
        data: Vec<u8>,
    },
    /// Every byte the block's program wrote by [`ECHO_GRACE`] after `req`,
    /// this connection's newest [`Message::Input`] it covers, is in the
    /// Output frames before this. It never says that output is the echo.
    /// Acks on a connection only increase. Negotiated with
    /// [`Features::ECHO_ACK`].
    EchoAck {
        block: BlockId,
        req: u64,
    },
    /// Bytes `client` wrote to an owner-only block's program, sent to its
    /// owner only, after they reached the program. `seq` counts each
    /// block's batches from 1. Never an event, so never replayed to anyone.
    /// Negotiated with [`Features::INPUT_GATE`].
    InputBatch {
        block: BlockId,
        client: ClientId,
        seq: u64,
        data: Vec<u8>,
    },
    /// `client`, verified as `principal`, asks for a grant on `block`; sent
    /// to the block's owner only, and never an event. Negotiated with
    /// [`Features::LEASE_REQUESTS`].
    LeaseRequested {
        block: BlockId,
        client: ClientId,
        principal: Principal,
    },
    /// A program in `block` reads `selection` (OSC 52); sent to the block's
    /// lease holder only, and never an event. Negotiated with
    /// [`Features::CLIPBOARD`].
    ClipboardRead {
        block: BlockId,
        selection: Selection,
    },
    /// Client `by` asks this client to show `session` (C64); never an
    /// event, never replayed after a reconnect. The server attaches
    /// nothing: the client decides. Negotiated with
    /// [`Features::SHOW_SESSION`].
    SessionShown {
        session: SessionId,
        by: ClientId,
    },
    /// Client `by` asks this client to run `action`, one it listed (C44);
    /// never an event, never replayed after a reconnect. Negotiated with
    /// [`Features::CLIENT_ACTIONS`].
    ActionRun {
        action: String,
        by: ClientId,
    },
    /// `client`, verified as `principal`, asks to run `block`'s agent again
    /// (`terminal.rerun`, D338); sent to the block's owner only, and never
    /// an event. `resume` asks to continue the saved conversation rather
    /// than start clean (D332). Negotiated with
    /// [`Features::RERUN_REQUESTS`].
    RerunRequested {
        block: BlockId,
        client: ClientId,
        principal: Principal,
        resume: bool,
        /// The agent's card (D336), so a supervisor knows which run to
        /// start again; empty for a block that names none.
        card: String,
    },
    /// The block's [`Echo`] changed, or the client just attached; it
    /// precedes the Output read after the change. Negotiated with
    /// [`Features::ECHO_ACK`].
    EchoMode {
        block: BlockId,
        mode: Echo,
    },
}

/// How long after writing a key the server waits for its echo before
/// acking it: [`Message::EchoAck`]'s grace.
pub const ECHO_GRACE: std::time::Duration = std::time::Duration::from_millis(50);

// Field ids share one space across messages, so a field means the same thing everywhere.
const REQ: u32 = 1;
const SESSION: u32 = 2;
const WINDOW: u32 = 3;
const BLOCK: u32 = 4;
const CLIENT: u32 = 5;
const NAME: u32 = 6;
const COLS: u32 = 7;
const ROWS: u32 = 8;
const DATA: u32 = 9;
const FEATURES: u32 = 10;
const CREATED: u32 = 11;
const REASON: u32 = 12;
const KIND: u32 = 13;
const OFFSET: u32 = 15;
const TOTAL: u32 = 16;
const HOLDER: u32 = 14;
const EPOCH: u32 = 17;
const SEQ: u32 = 18;
// 19 was Capture's history, retired with it.
const TITLE: u32 = 20;
const CODE: u32 = 21;
const METHOD: u32 = 22;
const ARGS: u32 = 23;
/// A program's exit code, its two's-complement bits.
const EXIT: u32 = 24;
const SIGNAL: u32 = 25;
/// A progress state, numbered as OSC 9;4 numbers them.
const PROGRESS: u32 = 26;
const PERCENT: u32 = 27;
const BODY: u32 = 28;
const COMMAND: u32 = 29;
/// A program's arguments: each a varint length, then its UTF-8 bytes.
const ARGV: u32 = 30;
const CWD: u32 = 31;
/// A process id.
const PID: u32 = 32;
/// A [`Side`]: 0 left, 1 right, 2 up, 3 down.
const SIDE: u32 = 33;
/// A [`Layout`] in its text form; empty for none.
const LAYOUT: u32 = 34;
const ZOOMED: u32 = 35;
// Hello and Welcome, with `Features::TAKEOVER`.
const TOKEN: u32 = 36;
/// An [`Echo`]: 1 kernel, 2 hidden, 3 program, anything else unknown.
const MODE: u32 = 37;
/// A UDP port.
const PORT: u32 = 38;
/// An association's id, 8 bytes.
const ASSOCIATION: u32 = 39;
/// An association's key, 32 bytes.
const KEY: u32 = 40;
/// A [`Transport`]: 1 socket, 2 datagram.
const TRANSPORT: u32 = 41;
/// A [`Principal`]'s id, such as `uid:1000`.
const PRINCIPAL: u32 = 42;
/// A [`Principal`]'s account name.
const USER: u32 = 43;
/// A [`Selection`]: 1 clipboard, 2 primary.
const SELECTION: u32 = 44;
/// A status record's id, its path; empty for the root.
const STATUS: u32 = 45;
/// An [`Axis`]: 0 columns, 1 rows.
const AXIS: u32 = 46;
/// A second block: the one to swap with, or to go beside.
const OTHER: u32 = 47;
/// A place in a list, from 0.
const INDEX: u32 = 48;
/// A [`Toward`]: 0 to 3 a side as [`SIDE`] numbers them, 4 next, 5
/// previous.
const TOWARD: u32 = 49;
/// A window's focused block.
const FOCUSED: u32 = 50;
/// A session entry's mark that the server made up its name: 1, or absent.
const GENERATED: u32 = 51;
/// A launch's mark that its client owns the block: 1, or absent.
const OWN: u32 = 52;
/// An owned block's owning client.
const OWNER: u32 = 53;
/// An owned block's mark that its owner is gone: 1, or absent.
const ORPHANED: u32 = 54;
/// An [`InputMode`]: 1 owner-only; absent or anything else open.
const INPUT: u32 = 55;
/// When a grant ends, unix ms on the server's clock.
const UNTIL: u32 = 56;
/// A peer's package version, in Hello and Welcome (C36): text, or absent
/// from a peer older than the field.
const VERSION: u32 = 57;
/// A launch's exact environment (C75): each name, then its value, as the
/// length-prefixed strings of [`ARGV`]. Present, even empty, is exact.
const ENV: u32 = 58;
/// How many descriptors a launch's frame passes (C75); absent is none.
const FDS: u32 = 59;
/// A launch's mark that the block stays once its program exits: 1, or
/// absent (C78). 58 and 59 are C75's.
const HOLD: u32 = 60;
/// A block entry's mark that its program has exited: 1, or absent (C78).
const EXITED: u32 = 61;
/// A [`TailscaleState`]: 1 running, 2 needs login, 3 stopped, 4 other (C27).
const TAILSCALE: u32 = 62;
/// A client entry's mark that it can be asked to show a session: 1 yes, 0
/// no, absent from an older server (C64).
const SHOWABLE: u32 = 70;
/// A `ShowSession`'s mark that it asks every other window: 1; a request
/// has this or a client, never neither (C64).
const EVERY: u32 = 71;
/// A launch's or agent entry's agent, role and card texts (D336).
const AGENT: u32 = 72;
const ROLE: u32 = 73;
const CARD: u32 = 74;
/// A forward's id, the client's choice (C81).
const FORWARD: u32 = 75;
/// A client action's name, or the names a client lists, joined by `\n` (C44).
const ACTION: u32 = 79;
/// A Hello's ask, and a Welcome's grant, of pixel-free image attaches: 1, or
/// absent (C53 S2b, D463). An older peer ignores the field.
const LAZY_IMAGES: u32 = 80;
/// The second [`Features`] word, left off while it is empty (D511).
const FEATURES_HI: u32 = 81;
/// A keymap's fingerprint (C43).
const KEYMAP_HASH: u32 = 82;
/// How many bindings a keymap holds (C43).
const KEYMAP_COUNT: u32 = 83;
/// 1 when a re-run asks to resume the saved conversation (D332).
const RESUME: u32 = 84;
/// Bytes of credit a [`Message::ForwardAck`] gives back.
const CREDIT: u32 = 76;
/// An archive record's id (C84).
const ARCHIVE: u32 = 77;
/// A launch's block whose workspace it starts in (D378).
const WORKSPACE_OF: u32 = 78;
/// Floating blocks (C42) in the text form of [`rusty_mux_core::floats_text`].
const FLOATS: u32 = 67;
/// A [`Message::StackFloat`]'s end: 1 top, 0 bottom.
const TOP: u32 = 68;
/// A launch's block type, the name of a configured plugin (C66, D608).
const BLOCK_TYPE: u32 = 85;
/// A launch's idempotency key (card #1635, D691).
const LAUNCH_KEY_ID: u32 = 86;
// IDs 1..=LAUNCH_KEY_ID are recognized. Extend this bound when adding field IDs.
pub(crate) const FIELD_COUNT: usize = LAUNCH_KEY_ID as usize;

mod ty {
    pub const HELLO: u8 = 0x01;
    pub const CREATE_SESSION: u8 = 0x02;
    pub const CREATE_WINDOW: u8 = 0x03;
    pub const CREATE_BLOCK: u8 = 0x04;
    pub const ATTACH: u8 = 0x05;
    pub const DETACH: u8 = 0x06;
    pub const ACQUIRE_LEASE: u8 = 0x07;
    pub const RELEASE_LEASE: u8 = 0x08;
    pub const INPUT: u8 = 0x09;
    pub const RESIZE: u8 = 0x0a;
    pub const CLOSE_BLOCK: u8 = 0x0b;
    pub const SYNC: u8 = 0x0c;
    // 0x0d was Capture, replaced by BlockCall's `terminal.format`.
    pub const LIST: u8 = 0x0e;
    pub const BLOCK_CALL: u8 = 0x0f;
    pub const RENAME: u8 = 0x10;
    pub const DISCONNECT: u8 = 0x11;
    pub const SPLIT: u8 = 0x12;
    pub const ZOOM: u8 = 0x13;
    pub const UNZOOM: u8 = 0x14;
    pub const OPEN_DATAGRAM: u8 = 0x15;
    pub const WHOAMI: u8 = 0x16;
    pub const API_HISTORY: u8 = 0x39;
    pub const BLOCK_TYPES: u8 = 0x3b;
    pub const CLOSE_WINDOW: u8 = 0x3a;
    pub const SELECT_WINDOW: u8 = 0x17;
    pub const RELOAD_CONFIG: u8 = 0x18;
    pub const RESIZE_SPLIT: u8 = 0x19;
    pub const SWAP_BLOCKS: u8 = 0x1a;
    pub const MOVE_BLOCK: u8 = 0x1b;
    pub const DETACH_BLOCK: u8 = 0x1c;
    pub const MOVE_WINDOW: u8 = 0x1d;
    pub const FOCUS_BLOCK: u8 = 0x1e;
    pub const MOVE_FOCUS: u8 = 0x1f;
    pub const NAME_SESSION: u8 = 0x20;
    pub const GRANT_LEASE: u8 = 0x21;
    pub const REVOKE_LEASE: u8 = 0x22;
    pub const REQUEST_LEASE: u8 = 0x23;
    pub const SHUTDOWN: u8 = 0x24;
    pub const SHARE_SESSION: u8 = 0x25;
    pub const UNSHARE_SESSION: u8 = 0x26;
    pub const OPEN_FORWARD: u8 = 0x27;
    pub const FORWARD_DATA: u8 = 0x2b;
    pub const FORWARD_ACK: u8 = 0x2c;
    pub const CLOSE_FORWARD: u8 = 0x2d;
    pub const SIGNAL_BLOCK: u8 = 0x28;
    pub const RELEASE_BLOCK: u8 = 0x29;
    pub const CLIPBOARD_REPLY: u8 = 0x2a;
    pub const SHOW_SESSION: u8 = 0x30;
    pub const ARCHIVE_BLOCK: u8 = 0x31;
    pub const ARCHIVE_LIST: u8 = 0x32;
    pub const ARCHIVE_SHOW: u8 = 0x33;
    pub const ARCHIVE_REPLAY: u8 = 0x34;
    pub const SET_ACTIONS: u8 = 0x35;
    pub const LIST_ACTIONS: u8 = 0x36;
    pub const RUN_ACTION: u8 = 0x37;
    pub const ARCHIVE_LABEL: u8 = 0x38;
    pub const PLACE_FLOAT: u8 = 0x2e;
    pub const STACK_FLOAT: u8 = 0x2f;
    pub const WELCOME: u8 = 0x81;
    pub const DONE: u8 = 0x82;
    pub const FAILED: u8 = 0x83;
    pub const EVENT: u8 = 0x84;
    pub const SNAPSHOT: u8 = 0x85;
    pub const READY: u8 = 0x86;
    pub const OUTPUT: u8 = 0x87;
    pub const CHECKPOINT: u8 = 0x88;
    pub const TEXT: u8 = 0x89;
    pub const ENTRY: u8 = 0x8a;
    pub const ECHO_ACK: u8 = 0x8b;
    pub const ECHO_MODE: u8 = 0x8c;
    pub const DATAGRAM: u8 = 0x8d;
    pub const INPUT_BATCH: u8 = 0x8e;
    pub const LEASE_REQUESTED: u8 = 0x8f;
    pub const HISTORY: u8 = 0x90;
    pub const CLIPBOARD_READ: u8 = 0x91;
    pub const SESSION_SHOWN: u8 = 0x92;
    pub const ACTION_RUN: u8 = 0x93;
    pub const RERUN_REQUESTED: u8 = 0x94;
}

impl Message {
    pub(crate) fn encode_body(&self, out: &mut Out) -> u8 {
        use Message as M;
        match self {
            M::Hello {
                features,
                resume,
                takeover,
                version,
                lazy_images,
            } => {
                put_cursor(put_features(out, *features), *resume);
                if *lazy_images {
                    out.varint(LAZY_IMAGES, 1);
                }
                if let Some(Takeover { client, token }) = takeover {
                    out.uuid(CLIENT, client.uuid()).uuid(TOKEN, *token);
                }
                if let Some(version) = version {
                    out.bytes(VERSION, version.as_bytes());
                }
                ty::HELLO
            }
            M::CreateSession { req, name } => {
                out.varint(REQ, *req).bytes(NAME, name.as_bytes());
                ty::CREATE_SESSION
            }
            M::CreateWindow { req, session, name } => {
                out.varint(REQ, *req)
                    .uuid(SESSION, session.uuid())
                    .bytes(NAME, name.as_bytes());
                ty::CREATE_WINDOW
            }
            M::CreateBlock {
                req,
                window,
                size,
                launch,
            } => {
                let out = out.varint(REQ, *req).uuid(WINDOW, window.uuid());
                put_size(out, *size);
                put_launch(out, launch);
                ty::CREATE_BLOCK
            }
            M::Attach { req, block } => req_block(out, *req, *block, ty::ATTACH),
            M::Detach { req } => {
                out.varint(REQ, *req);
                ty::DETACH
            }
            M::AcquireLease { req, block } => req_block(out, *req, *block, ty::ACQUIRE_LEASE),
            M::ReleaseLease { req, block } => req_block(out, *req, *block, ty::RELEASE_LEASE),
            M::Input { req, block, data } => {
                out.varint(REQ, *req)
                    .uuid(BLOCK, block.uuid())
                    .bytes(DATA, data);
                ty::INPUT
            }
            M::Resize { req, block, size } => {
                put_size(out.varint(REQ, *req).uuid(BLOCK, block.uuid()), *size);
                ty::RESIZE
            }
            M::CloseBlock { req, block } => req_block(out, *req, *block, ty::CLOSE_BLOCK),
            M::Sync { req } => {
                out.varint(REQ, *req);
                ty::SYNC
            }
            M::OpenDatagram { req } => {
                out.varint(REQ, *req);
                ty::OPEN_DATAGRAM
            }
            M::Datagram { req, port, id, key } => {
                out.varint(REQ, *req)
                    .varint(PORT, (*port).into())
                    .bytes(ASSOCIATION, id)
                    .bytes(KEY, &key.0);
                ty::DATAGRAM
            }
            M::List { req } => {
                out.varint(REQ, *req);
                ty::LIST
            }
            M::Whoami { req } => {
                out.varint(REQ, *req);
                ty::WHOAMI
            }
            M::ApiHistory { req } => {
                out.varint(REQ, *req);
                ty::API_HISTORY
            }
            M::BlockTypes { req } => {
                out.varint(REQ, *req);
                ty::BLOCK_TYPES
            }
            M::BlockCall {
                req,
                block,
                method,
                args,
            } => {
                out.varint(REQ, *req)
                    .uuid(BLOCK, block.uuid())
                    .bytes(METHOD, method.as_bytes())
                    .bytes(ARGS, &args::encode(args));
                ty::BLOCK_CALL
            }
            M::Rename { req, target, name } => {
                put_target(out.varint(REQ, *req), *target).bytes(NAME, name.as_bytes());
                ty::RENAME
            }
            M::Disconnect { req, client } => {
                out.varint(REQ, *req).uuid(CLIENT, client.uuid());
                ty::DISCONNECT
            }
            M::Split {
                req,
                block,
                side,
                launch,
            } => {
                let out = out
                    .varint(REQ, *req)
                    .uuid(BLOCK, block.uuid())
                    .varint(SIDE, side_wire(*side));
                put_launch(out, launch);
                ty::SPLIT
            }
            M::Zoom { req, block } => req_block(out, *req, *block, ty::ZOOM),
            M::Unzoom { req, window } => {
                out.varint(REQ, *req).uuid(WINDOW, window.uuid());
                ty::UNZOOM
            }
            M::SelectWindow { req, window } => {
                out.varint(REQ, *req).uuid(WINDOW, window.uuid());
                ty::SELECT_WINDOW
            }
            M::CloseWindow { req, window } => {
                out.varint(REQ, *req).uuid(WINDOW, window.uuid());
                ty::CLOSE_WINDOW
            }
            M::ReloadConfig { req } => {
                out.varint(REQ, *req);
                ty::RELOAD_CONFIG
            }
            M::Shutdown { req } => {
                out.varint(REQ, *req);
                ty::SHUTDOWN
            }
            M::SignalBlock { req, block, signal } => {
                out.varint(SIGNAL, signal.number().into());
                req_block(out, *req, *block, ty::SIGNAL_BLOCK)
            }
            M::ReleaseBlock { req, block } => req_block(out, *req, *block, ty::RELEASE_BLOCK),
            M::OpenForward {
                req,
                block,
                port,
                id,
            } => {
                out.varint(PORT, (*port).into()).varint(FORWARD, *id);
                req_block(out, *req, *block, ty::OPEN_FORWARD)
            }
            M::ForwardData { id, data } => {
                out.varint(FORWARD, *id).bytes(DATA, data);
                ty::FORWARD_DATA
            }
            M::ForwardAck { id, n } => {
                out.varint(FORWARD, *id).varint(CREDIT, (*n).into());
                ty::FORWARD_ACK
            }
            M::CloseForward { id, reason } => {
                out.varint(FORWARD, *id);
                if let Some(reason) = reason {
                    out.bytes(REASON, reason.as_bytes());
                }
                ty::CLOSE_FORWARD
            }
            M::ArchiveBlock {
                req,
                block,
                card,
                label,
                why,
            } => {
                out.varint(REQ, *req).uuid(BLOCK, block.uuid());
                for (id, text) in [(CARD, card), (NAME, label), (REASON, why)] {
                    if let Some(text) = text {
                        out.bytes(id, text.as_bytes());
                    }
                }
                ty::ARCHIVE_BLOCK
            }
            M::ArchiveList { req, card, before } => {
                out.varint(REQ, *req);
                if let Some(card) = card {
                    out.bytes(CARD, card.as_bytes());
                }
                if let Some(before) = before {
                    out.bytes(ARCHIVE, before.as_bytes());
                }
                ty::ARCHIVE_LIST
            }
            M::ArchiveShow { req, id } => {
                out.varint(REQ, *req).bytes(ARCHIVE, id.as_bytes());
                ty::ARCHIVE_SHOW
            }
            M::ArchiveReplay {
                req,
                window,
                size,
                id,
            } => {
                let out = out.varint(REQ, *req).uuid(WINDOW, window.uuid());
                put_size(out, *size);
                out.bytes(ARCHIVE, id.as_bytes());
                ty::ARCHIVE_REPLAY
            }
            M::ArchiveLabel { req, id, rating } => {
                out.varint(REQ, *req).bytes(ARCHIVE, id.as_bytes());
                if let Some(rating) = rating {
                    out.bytes(NAME, rating.as_bytes());
                }
                ty::ARCHIVE_LABEL
            }
            M::SetActions { req, actions } => {
                out.varint(REQ, *req)
                    .bytes(ACTION, actions.join("\n").as_bytes());
                ty::SET_ACTIONS
            }
            M::ListActions { req, client } => {
                out.varint(REQ, *req).uuid(CLIENT, client.uuid());
                ty::LIST_ACTIONS
            }
            M::RunAction {
                req,
                client,
                action,
            } => {
                out.varint(REQ, *req)
                    .uuid(CLIENT, client.uuid())
                    .bytes(ACTION, action.as_bytes());
                ty::RUN_ACTION
            }
            M::ShowSession { req, session, to } => {
                out.varint(REQ, *req).uuid(SESSION, session.uuid());
                match to {
                    ShowTo::Client(client) => out.uuid(CLIENT, client.uuid()),
                    ShowTo::Others => out.varint(EVERY, 1),
                };
                ty::SHOW_SESSION
            }
            M::ClipboardReply {
                req,
                block,
                selection,
                data,
            } => {
                out.varint(SELECTION, selection_wire(*selection));
                if let Some(data) = data {
                    out.bytes(DATA, data);
                }
                req_block(out, *req, *block, ty::CLIPBOARD_REPLY)
            }
            M::ResizeSplit {
                req,
                block,
                axis,
                share,
            } => {
                out.varint(REQ, *req)
                    .uuid(BLOCK, block.uuid())
                    .varint(AXIS, axis_wire(*axis))
                    .varint(PERCENT, share.percent().into());
                ty::RESIZE_SPLIT
            }
            M::SwapBlocks { req, block, other } => {
                out.varint(REQ, *req)
                    .uuid(BLOCK, block.uuid())
                    .uuid(OTHER, other.uuid());
                ty::SWAP_BLOCKS
            }
            M::MoveBlock {
                req,
                block,
                beside,
                side,
            } => {
                out.varint(REQ, *req)
                    .uuid(BLOCK, block.uuid())
                    .varint(SIDE, side_wire(*side));
                if let Some(beside) = beside {
                    out.uuid(OTHER, beside.uuid());
                }
                ty::MOVE_BLOCK
            }
            M::DetachBlock { req, block } => req_block(out, *req, *block, ty::DETACH_BLOCK),
            M::PlaceFloat { req, block, at } => {
                let float = Float {
                    block: *block,
                    at: *at,
                };
                out.varint(REQ, *req)
                    .uuid(BLOCK, block.uuid())
                    .bytes(FLOATS, float.to_string().as_bytes());
                ty::PLACE_FLOAT
            }
            M::StackFloat { req, block, top } => {
                out.varint(REQ, *req)
                    .uuid(BLOCK, block.uuid())
                    .varint(TOP, u64::from(*top));
                ty::STACK_FLOAT
            }
            M::MoveWindow { req, window, index } => {
                out.varint(REQ, *req)
                    .uuid(WINDOW, window.uuid())
                    .varint(INDEX, index_wire(*index));
                ty::MOVE_WINDOW
            }
            M::FocusBlock { req, block } => req_block(out, *req, *block, ty::FOCUS_BLOCK),
            M::MoveFocus {
                req,
                window,
                toward,
            } => {
                out.varint(REQ, *req)
                    .uuid(WINDOW, window.uuid())
                    .varint(TOWARD, toward_wire(*toward));
                ty::MOVE_FOCUS
            }
            M::NameSession { req, session, name } => {
                out.varint(REQ, *req)
                    .uuid(SESSION, session.uuid())
                    .bytes(NAME, name.as_bytes());
                ty::NAME_SESSION
            }
            M::GrantLease {
                req,
                block,
                client,
                until,
            } => {
                out.varint(REQ, *req)
                    .uuid(BLOCK, block.uuid())
                    .uuid(CLIENT, client.uuid())
                    .varint(UNTIL, *until);
                ty::GRANT_LEASE
            }
            M::ShareSession {
                req,
                session,
                client,
                until,
            } => {
                out.varint(REQ, *req)
                    .uuid(SESSION, session.uuid())
                    .uuid(CLIENT, client.uuid())
                    .varint(UNTIL, *until);
                ty::SHARE_SESSION
            }
            M::UnshareSession {
                req,
                session,
                client,
            } => {
                out.varint(REQ, *req)
                    .uuid(SESSION, session.uuid())
                    .uuid(CLIENT, client.uuid());
                ty::UNSHARE_SESSION
            }
            M::RevokeLease { req, block, client } => {
                out.varint(REQ, *req)
                    .uuid(BLOCK, block.uuid())
                    .uuid(CLIENT, client.uuid());
                ty::REVOKE_LEASE
            }
            M::RequestLease { req, block } => req_block(out, *req, *block, ty::REQUEST_LEASE),
            M::InputBatch {
                block,
                client,
                seq,
                data,
            } => {
                out.uuid(BLOCK, block.uuid())
                    .uuid(CLIENT, client.uuid())
                    .varint(SEQ, *seq)
                    .bytes(DATA, data);
                ty::INPUT_BATCH
            }
            M::LeaseRequested {
                block,
                client,
                principal,
            } => {
                out.uuid(BLOCK, block.uuid()).uuid(CLIENT, client.uuid());
                put_principal(out, principal);
                ty::LEASE_REQUESTED
            }
            M::SessionShown { session, by } => {
                out.uuid(SESSION, session.uuid()).uuid(CLIENT, by.uuid());
                ty::SESSION_SHOWN
            }
            M::RerunRequested {
                block,
                client,
                principal,
                resume,
                card,
            } => {
                out.uuid(BLOCK, block.uuid()).uuid(CLIENT, client.uuid());
                put_principal(out, principal);
                if *resume {
                    out.varint(RESUME, 1);
                }
                if !card.is_empty() {
                    out.bytes(CARD, card.as_bytes());
                }
                ty::RERUN_REQUESTED
            }
            M::ActionRun { action, by } => {
                out.bytes(ACTION, action.as_bytes()).uuid(CLIENT, by.uuid());
                ty::ACTION_RUN
            }
            M::ClipboardRead { block, selection } => {
                out.uuid(BLOCK, block.uuid())
                    .varint(SELECTION, selection_wire(*selection));
                ty::CLIPBOARD_READ
            }
            M::Welcome {
                features,
                client,
                cursor,
                token,
                version,
                lazy_images,
            } => {
                let out = put_features(out, *features).uuid(CLIENT, client.uuid());
                if *lazy_images {
                    out.varint(LAZY_IMAGES, 1);
                }
                if let Some(token) = token {
                    out.uuid(TOKEN, *token);
                }
                if let Some(version) = version {
                    out.bytes(VERSION, version.as_bytes());
                }
                put_cursor(out, *cursor);
                ty::WELCOME
            }
            M::Done { req, created } => {
                out.varint(REQ, *req);
                if let Some(id) = created {
                    out.uuid(CREATED, *id);
                }
                ty::DONE
            }
            M::Failed { req, reason, code } => {
                out.varint(REQ, *req).bytes(REASON, reason.as_bytes());
                if let Some(code) = code {
                    out.varint(CODE, code.wire());
                }
                ty::FAILED
            }
            M::Text { req, text } => {
                out.varint(REQ, *req).bytes(DATA, text.as_bytes());
                ty::TEXT
            }
            M::Entry { req, entry } => {
                put_entry(out.varint(REQ, *req), entry);
                ty::ENTRY
            }
            M::Event { seq, event } => {
                if let Some(seq) = seq {
                    out.varint(SEQ, *seq);
                }
                put_event(out, event);
                ty::EVENT
            }
            M::Snapshot { block, data } => {
                out.uuid(BLOCK, block.uuid()).bytes(DATA, data);
                ty::SNAPSHOT
            }
            M::Checkpoint {
                block,
                offset,
                total,
                data,
            } => {
                out.uuid(BLOCK, block.uuid())
                    .varint(OFFSET, *offset)
                    .varint(TOTAL, *total)
                    .bytes(DATA, data);
                ty::CHECKPOINT
            }
            M::History {
                block,
                offset,
                total,
                data,
            } => {
                out.uuid(BLOCK, block.uuid())
                    .varint(OFFSET, *offset)
                    .varint(TOTAL, *total)
                    .bytes(DATA, data);
                ty::HISTORY
            }
            M::Ready { block } => {
                out.uuid(BLOCK, block.uuid());
                ty::READY
            }
            M::Output { block, data } => {
                out.uuid(BLOCK, block.uuid()).bytes(DATA, data);
                ty::OUTPUT
            }
            M::EchoAck { block, req } => {
                out.uuid(BLOCK, block.uuid()).varint(REQ, *req);
                ty::ECHO_ACK
            }
            M::EchoMode { block, mode } => {
                out.uuid(BLOCK, block.uuid()).varint(MODE, mode.wire());
                ty::ECHO_MODE
            }
        }
    }

    pub(crate) fn decode_body(message: u8, body: &[u8]) -> Result<Self, Error> {
        use Message as M;
        let f = In::parse(message, body)?;
        Ok(match message {
            ty::HELLO => M::Hello {
                features: get_features(&f)?,
                resume: get_cursor(&f)?,
                takeover: get_takeover(&f)?,
                version: f.opt(VERSION, In::bytes)?.and_then(version_text),
                lazy_images: f.opt(LAZY_IMAGES, In::varint)? == Some(1),
            },
            ty::CREATE_SESSION => M::CreateSession {
                req: f.varint(REQ)?,
                name: f.string(NAME)?,
            },
            ty::CREATE_WINDOW => M::CreateWindow {
                req: f.varint(REQ)?,
                session: session(&f, SESSION)?,
                name: f.string(NAME)?,
            },
            ty::CREATE_BLOCK => M::CreateBlock {
                req: f.varint(REQ)?,
                window: window(&f, WINDOW)?,
                size: get_size(&f)?,
                launch: get_launch(&f)?,
            },
            ty::ATTACH => M::Attach {
                req: f.varint(REQ)?,
                block: block(&f, BLOCK)?,
            },
            ty::DETACH => M::Detach {
                req: f.varint(REQ)?,
            },
            ty::ACQUIRE_LEASE => M::AcquireLease {
                req: f.varint(REQ)?,
                block: block(&f, BLOCK)?,
            },
            ty::RELEASE_LEASE => M::ReleaseLease {
                req: f.varint(REQ)?,
                block: block(&f, BLOCK)?,
            },
            ty::INPUT => M::Input {
                req: f.varint(REQ)?,
                block: block(&f, BLOCK)?,
                data: f.bytes(DATA)?.to_vec(),
            },
            ty::RESIZE => M::Resize {
                req: f.varint(REQ)?,
                block: block(&f, BLOCK)?,
                size: get_size(&f)?,
            },
            ty::SYNC => M::Sync {
                req: f.varint(REQ)?,
            },
            ty::OPEN_DATAGRAM => M::OpenDatagram {
                req: f.varint(REQ)?,
            },
            ty::DATAGRAM => M::Datagram {
                req: f.varint(REQ)?,
                port: f.u16(PORT)?,
                id: f
                    .bytes(ASSOCIATION)?
                    .try_into()
                    .map_err(|_| f.invalid(ASSOCIATION))?,
                key: DatagramKey(
                    f.bytes(KEY)?
                        .try_into()
                        .map_err(|_| f.invalid(LAUNCH_KEY_ID))?,
                ),
            },
            ty::CLOSE_BLOCK => M::CloseBlock {
                req: f.varint(REQ)?,
                block: block(&f, BLOCK)?,
            },
            ty::LIST => M::List {
                req: f.varint(REQ)?,
            },
            ty::WHOAMI => M::Whoami {
                req: f.varint(REQ)?,
            },
            ty::API_HISTORY => M::ApiHistory {
                req: f.varint(REQ)?,
            },
            ty::BLOCK_TYPES => M::BlockTypes {
                req: f.varint(REQ)?,
            },
            ty::BLOCK_CALL => M::BlockCall {
                req: f.varint(REQ)?,
                block: block(&f, BLOCK)?,
                method: f.string(METHOD)?,
                args: args::decode(f.bytes(ARGS)?).ok_or_else(|| f.invalid(ARGS))?,
            },
            ty::RENAME => M::Rename {
                req: f.varint(REQ)?,
                target: get_target(&f)?,
                name: f.string(NAME)?,
            },
            ty::DISCONNECT => M::Disconnect {
                req: f.varint(REQ)?,
                client: client(&f, CLIENT)?,
            },
            ty::SPLIT => M::Split {
                req: f.varint(REQ)?,
                block: block(&f, BLOCK)?,
                side: get_side(&f)?,
                launch: get_launch(&f)?,
            },
            ty::ZOOM => M::Zoom {
                req: f.varint(REQ)?,
                block: block(&f, BLOCK)?,
            },
            ty::UNZOOM => M::Unzoom {
                req: f.varint(REQ)?,
                window: window(&f, WINDOW)?,
            },
            ty::SELECT_WINDOW => M::SelectWindow {
                req: f.varint(REQ)?,
                window: window(&f, WINDOW)?,
            },
            ty::CLOSE_WINDOW => M::CloseWindow {
                req: f.varint(REQ)?,
                window: window(&f, WINDOW)?,
            },
            ty::RELOAD_CONFIG => M::ReloadConfig {
                req: f.varint(REQ)?,
            },
            ty::SHUTDOWN => M::Shutdown {
                req: f.varint(REQ)?,
            },
            ty::SIGNAL_BLOCK => M::SignalBlock {
                req: f.varint(REQ)?,
                block: block(&f, BLOCK)?,
                signal: BlockSignal::from_number(f.varint(SIGNAL)?)
                    .ok_or_else(|| f.invalid(SIGNAL))?,
            },
            ty::RELEASE_BLOCK => M::ReleaseBlock {
                req: f.varint(REQ)?,
                block: block(&f, BLOCK)?,
            },
            ty::OPEN_FORWARD => M::OpenForward {
                req: f.varint(REQ)?,
                block: block(&f, BLOCK)?,
                port: u16::try_from(f.varint(PORT)?).map_err(|_| f.invalid(PORT))?,
                id: f.varint(FORWARD)?,
            },
            ty::FORWARD_DATA => M::ForwardData {
                id: f.varint(FORWARD)?,
                data: f.bytes(DATA)?.to_vec(),
            },
            ty::FORWARD_ACK => M::ForwardAck {
                id: f.varint(FORWARD)?,
                n: u32::try_from(f.varint(CREDIT)?).map_err(|_| f.invalid(CREDIT))?,
            },
            ty::CLOSE_FORWARD => M::CloseForward {
                id: f.varint(FORWARD)?,
                reason: f.opt(REASON, |f, id| f.string(id))?,
            },
            ty::ARCHIVE_BLOCK => M::ArchiveBlock {
                req: f.varint(REQ)?,
                block: block(&f, BLOCK)?,
                card: f.opt(CARD, In::string)?,
                label: f.opt(NAME, In::string)?,
                why: f.opt(REASON, In::string)?,
            },
            ty::ARCHIVE_LIST => M::ArchiveList {
                req: f.varint(REQ)?,
                card: f.opt(CARD, In::string)?,
                before: f.opt(ARCHIVE, In::string)?,
            },
            ty::ARCHIVE_SHOW => M::ArchiveShow {
                req: f.varint(REQ)?,
                id: f.string(ARCHIVE)?,
            },
            ty::ARCHIVE_REPLAY => M::ArchiveReplay {
                req: f.varint(REQ)?,
                window: window(&f, WINDOW)?,
                size: get_size(&f)?,
                id: f.string(ARCHIVE)?,
            },
            ty::ARCHIVE_LABEL => M::ArchiveLabel {
                req: f.varint(REQ)?,
                id: f.string(ARCHIVE)?,
                rating: f.opt(NAME, In::string)?,
            },
            ty::SHOW_SESSION => M::ShowSession {
                req: f.varint(REQ)?,
                session: session(&f, SESSION)?,
                // A request that names no one is invalid, not a broadcast.
                to: match (f.opt(CLIENT, client)?, f.opt(EVERY, In::varint)?) {
                    (Some(client), None) => ShowTo::Client(client),
                    (None, Some(1)) => ShowTo::Others,
                    _ => return Err(f.invalid(EVERY)),
                },
            },
            ty::SET_ACTIONS => M::SetActions {
                req: f.varint(REQ)?,
                // No names is no field.
                actions: match f.opt(ACTION, In::string)? {
                    None => Vec::new(),
                    Some(names) if names.is_empty() => Vec::new(),
                    // Bound the list before it is split into entries; the
                    // server checks each name (C44, D422).
                    Some(names) if names.len() > ACTIONS_WIRE_MAX => {
                        return Err(f.invalid(ACTION));
                    }
                    Some(names) => names.split('\n').map(str::to_owned).collect(),
                },
            },
            ty::LIST_ACTIONS => M::ListActions {
                req: f.varint(REQ)?,
                client: client(&f, CLIENT)?,
            },
            ty::RUN_ACTION => M::RunAction {
                req: f.varint(REQ)?,
                client: client(&f, CLIENT)?,
                action: f.string(ACTION)?,
            },
            ty::RERUN_REQUESTED => M::RerunRequested {
                block: block(&f, BLOCK)?,
                client: client(&f, CLIENT)?,
                principal: principal(&f, PRINCIPAL)?,
                resume: f.opt(RESUME, In::varint)? == Some(1),
                card: f.opt(CARD, In::string)?.unwrap_or_default(),
            },
            ty::ACTION_RUN => M::ActionRun {
                action: f.string(ACTION)?,
                by: client(&f, CLIENT)?,
            },
            ty::SESSION_SHOWN => M::SessionShown {
                session: session(&f, SESSION)?,
                by: client(&f, CLIENT)?,
            },
            ty::CLIPBOARD_REPLY => M::ClipboardReply {
                req: f.varint(REQ)?,
                block: block(&f, BLOCK)?,
                selection: selection(&f)?,
                data: f.opt(DATA, |f, id| f.bytes(id).map(<[u8]>::to_vec))?,
            },
            ty::RESIZE_SPLIT => M::ResizeSplit {
                req: f.varint(REQ)?,
                block: block(&f, BLOCK)?,
                axis: get_axis(&f)?,
                share: u8::try_from(f.varint(PERCENT)?)
                    .ok()
                    .and_then(Share::new)
                    .ok_or_else(|| f.invalid(PERCENT))?,
            },
            ty::SWAP_BLOCKS => M::SwapBlocks {
                req: f.varint(REQ)?,
                block: block(&f, BLOCK)?,
                other: block(&f, OTHER)?,
            },
            ty::MOVE_BLOCK => M::MoveBlock {
                req: f.varint(REQ)?,
                block: block(&f, BLOCK)?,
                beside: f.opt(OTHER, block)?,
                side: get_side(&f)?,
            },
            ty::DETACH_BLOCK => M::DetachBlock {
                req: f.varint(REQ)?,
                block: block(&f, BLOCK)?,
            },
            ty::PLACE_FLOAT => M::PlaceFloat {
                req: f.varint(REQ)?,
                block: block(&f, BLOCK)?,
                at: f
                    .string(FLOATS)?
                    .parse::<Float>()
                    .map(|float| float.at)
                    .map_err(|_| f.invalid(FLOATS))?,
            },
            ty::STACK_FLOAT => M::StackFloat {
                req: f.varint(REQ)?,
                block: block(&f, BLOCK)?,
                top: match f.varint(TOP)? {
                    0 => false,
                    1 => true,
                    _ => return Err(f.invalid(TOP)),
                },
            },
            ty::MOVE_WINDOW => M::MoveWindow {
                req: f.varint(REQ)?,
                window: window(&f, WINDOW)?,
                index: get_index(&f)?,
            },
            ty::FOCUS_BLOCK => M::FocusBlock {
                req: f.varint(REQ)?,
                block: block(&f, BLOCK)?,
            },
            ty::MOVE_FOCUS => M::MoveFocus {
                req: f.varint(REQ)?,
                window: window(&f, WINDOW)?,
                toward: get_toward(&f)?,
            },
            ty::NAME_SESSION => M::NameSession {
                req: f.varint(REQ)?,
                session: session(&f, SESSION)?,
                name: f.string(NAME)?,
            },
            ty::GRANT_LEASE => M::GrantLease {
                req: f.varint(REQ)?,
                block: block(&f, BLOCK)?,
                client: client(&f, CLIENT)?,
                until: f.varint(UNTIL)?,
            },
            ty::SHARE_SESSION => M::ShareSession {
                req: f.varint(REQ)?,
                session: session(&f, SESSION)?,
                client: client(&f, CLIENT)?,
                until: f.varint(UNTIL)?,
            },
            ty::UNSHARE_SESSION => M::UnshareSession {
                req: f.varint(REQ)?,
                session: session(&f, SESSION)?,
                client: client(&f, CLIENT)?,
            },
            ty::REVOKE_LEASE => M::RevokeLease {
                req: f.varint(REQ)?,
                block: block(&f, BLOCK)?,
                client: client(&f, CLIENT)?,
            },
            ty::INPUT_BATCH => M::InputBatch {
                block: block(&f, BLOCK)?,
                client: client(&f, CLIENT)?,
                seq: f.varint(SEQ)?,
                data: f.bytes(DATA)?.to_vec(),
            },
            ty::REQUEST_LEASE => M::RequestLease {
                req: f.varint(REQ)?,
                block: block(&f, BLOCK)?,
            },
            ty::CLIPBOARD_READ => M::ClipboardRead {
                block: block(&f, BLOCK)?,
                selection: selection(&f)?,
            },
            ty::LEASE_REQUESTED => M::LeaseRequested {
                block: block(&f, BLOCK)?,
                client: client(&f, CLIENT)?,
                principal: principal(&f, PRINCIPAL)?,
            },
            ty::WELCOME => M::Welcome {
                features: get_features(&f)?,
                client: client(&f, CLIENT)?,
                cursor: get_cursor(&f)?,
                token: f.opt(TOKEN, In::uuid)?,
                version: f.opt(VERSION, In::bytes)?.and_then(version_text),
                lazy_images: f.opt(LAZY_IMAGES, In::varint)? == Some(1),
            },
            ty::DONE => M::Done {
                req: f.varint(REQ)?,
                created: f.opt(CREATED, In::uuid)?,
            },
            ty::FAILED => M::Failed {
                req: f.varint(REQ)?,
                reason: f.string(REASON)?,
                code: f.opt(CODE, In::varint)?.and_then(Code::from_wire),
            },
            ty::TEXT => M::Text {
                req: f.varint(REQ)?,
                text: f.string(DATA)?,
            },
            ty::ENTRY => M::Entry {
                req: f.varint(REQ)?,
                entry: get_entry(&f)?,
            },
            ty::EVENT => M::Event {
                seq: f.opt(SEQ, In::varint)?,
                event: get_event(&f)?,
            },
            ty::SNAPSHOT => M::Snapshot {
                block: block(&f, BLOCK)?,
                data: f.bytes(DATA)?.to_vec(),
            },
            ty::CHECKPOINT => M::Checkpoint {
                block: block(&f, BLOCK)?,
                offset: f.varint(OFFSET)?,
                total: f.varint(TOTAL)?,
                data: f.bytes(DATA)?.to_vec(),
            },
            ty::HISTORY => M::History {
                block: block(&f, BLOCK)?,
                offset: f.varint(OFFSET)?,
                total: f.varint(TOTAL)?,
                data: f.bytes(DATA)?.to_vec(),
            },
            ty::READY => M::Ready {
                block: block(&f, BLOCK)?,
            },
            ty::OUTPUT => M::Output {
                block: block(&f, BLOCK)?,
                data: f.bytes(DATA)?.to_vec(),
            },
            ty::ECHO_ACK => M::EchoAck {
                block: block(&f, BLOCK)?,
                req: f.varint(REQ)?,
            },
            ty::ECHO_MODE => M::EchoMode {
                block: block(&f, BLOCK)?,
                mode: Echo::from_wire(f.varint(MODE)?),
            },
            other => return Err(Error::UnknownType(other)),
        })
    }
}

fn req_block(out: &mut Out, req: u64, block: BlockId, message: u8) -> u8 {
    out.varint(REQ, req).uuid(BLOCK, block.uuid());
    message
}

fn put_size(out: &mut Out, size: Size) {
    out.varint(COLS, size.cols().into())
        .varint(ROWS, size.rows().into());
}

fn get_size(f: &In<'_>) -> Result<Size, Error> {
    Size::new(f.u16(COLS)?, f.u16(ROWS)?).map_err(|_| f.invalid(COLS))
}

fn put_launch(out: &mut Out, launch: &Launch) {
    if let Some(Program { command, args }) = &launch.program {
        out.bytes(COMMAND, command.as_bytes())
            .bytes(ARGV, &strings(args));
    }
    if let Some(cwd) = &launch.cwd {
        out.bytes(CWD, cwd.as_bytes());
    }
    if launch.own {
        out.varint(OWN, 1);
    }
    if launch.hold {
        out.varint(HOLD, 1);
    }
    if let Some(meta) = &launch.agent {
        put_meta(out, meta);
    }
    if let Some(block) = launch.workspace_of {
        out.uuid(WORKSPACE_OF, block.uuid());
    }
    if let Some(ty) = &launch.block_type {
        out.bytes(BLOCK_TYPE, ty.as_bytes());
    }
    if let Some(key) = &launch.key {
        out.bytes(LAUNCH_KEY_ID, key.as_bytes());
    }
    put_input(out, launch.input);
    if let Some(env) = &launch.env {
        out.bytes(ENV, &strings(env.iter().flat_map(|(k, v)| [k, v])));
    }
    if launch.fds > 0 {
        out.varint(FDS, launch.fds.into());
    }
}

/// `items` as length-prefixed strings, the encoding of [`ARGV`] and [`ENV`].
fn strings<'a>(items: impl IntoIterator<Item = &'a String>) -> Vec<u8> {
    let mut w = Writer::new();
    for item in items {
        varint::write(&mut w, item.len() as u64);
        w.write_bytes(item.as_bytes());
    }
    w.into_vec()
}

/// Only owner-only travels: absent is open.
fn put_input(out: &mut Out, input: InputMode) {
    if input == InputMode::OwnerOnly {
        out.varint(INPUT, 1);
    }
}

fn get_input(f: &In<'_>) -> Result<InputMode, Error> {
    Ok(match f.opt(INPUT, In::varint)? {
        Some(1) => InputMode::OwnerOnly,
        _ => InputMode::Open,
    })
}

/// Arguments only with a command.
fn get_launch(f: &In<'_>) -> Result<Launch, Error> {
    let command = f.opt(COMMAND, In::string)?;
    let argv = f.opt(ARGV, In::bytes)?;
    let program = match (command, argv) {
        (None, None) => None,
        (None, Some(_)) => return Err(f.invalid(ARGV)),
        (Some(command), argv) => Some(Program {
            command,
            args: get_argv(argv.unwrap_or_default()).ok_or_else(|| f.invalid(ARGV))?,
        }),
    };
    Ok(Launch {
        program,
        cwd: f.opt(CWD, In::string)?,
        own: f.opt(OWN, In::varint)? == Some(1),
        input: get_input(f)?,
        env: f
            .opt(ENV, In::bytes)?
            .map(|bytes| get_env(bytes).ok_or_else(|| f.invalid(ENV)))
            .transpose()?,
        fds: match f.opt(FDS, In::varint)? {
            None => 0,
            Some(n) => u8::try_from(n).map_err(|_| f.invalid(FDS))?,
        },
        hold: f.opt(HOLD, In::varint)? == Some(1),
        agent: get_meta(f)?,
        workspace_of: f.opt(WORKSPACE_OF, In::uuid)?.map(BlockId::from_uuid),
        block_type: f.opt(BLOCK_TYPE, In::string)?,
        key: f
            .opt(LAUNCH_KEY_ID, In::string)?
            .map(|key| {
                Launch::key_is_valid(&key)
                    .then_some(key)
                    .ok_or_else(|| f.invalid(LAUNCH_KEY_ID))
            })
            .transpose()?,
    })
}

fn put_meta(out: &mut Out, meta: &AgentMeta) {
    out.bytes(AGENT, meta.agent.as_bytes())
        .bytes(ROLE, meta.role.as_bytes())
        .bytes(CARD, meta.card.as_bytes());
}

/// All three texts or none; a partial or invalid set is malformed.
fn get_meta(f: &In<'_>) -> Result<Option<AgentMeta>, Error> {
    let Some(agent) = f.opt(AGENT, In::string)? else {
        return match (f.opt(ROLE, In::string)?, f.opt(CARD, In::string)?) {
            (None, None) => Ok(None),
            _ => Err(f.invalid(AGENT)),
        };
    };
    let meta = AgentMeta {
        agent,
        role: f.string(ROLE)?,
        card: f.string(CARD)?,
    };
    if meta.is_valid() {
        Ok(Some(meta))
    } else {
        Err(f.invalid(AGENT))
    }
}

/// Name and value pairs; an odd count is malformed.
fn get_env(bytes: &[u8]) -> Option<Vec<(String, String)>> {
    let flat = get_argv(bytes)?;
    if flat.len() % 2 != 0 {
        return None;
    }
    let mut it = flat.into_iter();
    let mut env = Vec::with_capacity(it.len() / 2);
    while let (Some(name), Some(value)) = (it.next(), it.next()) {
        env.push((name, value));
    }
    Some(env)
}

fn get_argv(bytes: &[u8]) -> Option<Vec<String>> {
    let mut r = Reader::new(bytes);
    let mut args = Vec::new();
    while !r.is_empty() {
        let len = usize::try_from(varint::read(&mut r).ok()?).ok()?;
        args.push(String::from_utf8(r.read_bytes(len).ok()?.to_vec()).ok()?);
    }
    Some(args)
}

/// The first word always; the second only when it holds a feature.
fn put_features(out: &mut Out, features: Features) -> &mut Out {
    out.varint(FEATURES, features.bits());
    if features.high_bits() != 0 {
        out.varint(FEATURES_HI, features.high_bits());
    }
    out
}

/// Both words; a peer that sends no second word has none of its features.
fn get_features(f: &In<'_>) -> Result<Features, Error> {
    Ok(Features::from_words(
        f.varint(FEATURES)?,
        f.opt(FEATURES_HI, In::varint)?.unwrap_or(0),
    ))
}

fn put_cursor(out: &mut Out, cursor: Option<Cursor>) {
    if let Some(Cursor { epoch, seq }) = cursor {
        out.uuid(EPOCH, epoch).varint(SEQ, seq);
    }
}

/// Both cursor fields or neither.
fn get_cursor(f: &In<'_>) -> Result<Option<Cursor>, Error> {
    if f.opt(EPOCH, In::uuid)?.is_none() && f.opt(SEQ, In::varint)?.is_none() {
        return Ok(None);
    }
    Ok(Some(Cursor {
        epoch: f.uuid(EPOCH)?,
        seq: f.varint(SEQ)?,
    }))
}

/// Both takeover fields or neither.
fn get_takeover(f: &In<'_>) -> Result<Option<Takeover>, Error> {
    if f.opt(CLIENT, In::uuid)?.is_none() && f.opt(TOKEN, In::uuid)?.is_none() {
        return Ok(None);
    }
    Ok(Some(Takeover {
        client: client(f, CLIENT)?,
        token: f.uuid(TOKEN)?,
    }))
}

fn session(f: &In<'_>, id: u32) -> Result<SessionId, Error> {
    f.uuid(id).map(SessionId::from_uuid)
}

fn window(f: &In<'_>, id: u32) -> Result<WindowId, Error> {
    f.uuid(id).map(WindowId::from_uuid)
}

fn block(f: &In<'_>, id: u32) -> Result<BlockId, Error> {
    f.uuid(id).map(BlockId::from_uuid)
}

fn client(f: &In<'_>, id: u32) -> Result<ClientId, Error> {
    f.uuid(id).map(ClientId::from_uuid)
}

/// An entity of any kind, by the field its id travels in.
fn put_target(out: &mut Out, target: EntityId) -> &mut Out {
    match target {
        EntityId::Session(id) => out.uuid(SESSION, id.uuid()),
        EntityId::Window(id) => out.uuid(WINDOW, id.uuid()),
        EntityId::Block(id) => out.uuid(BLOCK, id.uuid()),
        EntityId::Client(id) => out.uuid(CLIENT, id.uuid()),
    }
}

/// Exactly one of the four id fields.
fn get_target(f: &In<'_>) -> Result<EntityId, Error> {
    let found = [
        f.opt(SESSION, session)?.map(EntityId::Session),
        f.opt(WINDOW, window)?.map(EntityId::Window),
        f.opt(BLOCK, block)?.map(EntityId::Block),
        f.opt(CLIENT, client)?.map(EntityId::Client),
    ];
    let mut present = found.into_iter().flatten();
    match (present.next(), present.next()) {
        (Some(target), None) => Ok(target),
        _ => Err(f.invalid(SESSION)),
    }
}

const SIDES: [Side; 4] = [Side::Left, Side::Right, Side::Up, Side::Down];

fn side_wire(side: Side) -> u64 {
    match side {
        Side::Left => 0,
        Side::Right => 1,
        Side::Up => 2,
        Side::Down => 3,
    }
}

fn get_side(f: &In<'_>) -> Result<Side, Error> {
    usize::try_from(f.varint(SIDE)?)
        .ok()
        .and_then(|i| SIDES.get(i).copied())
        .ok_or_else(|| f.invalid(SIDE))
}

fn axis_wire(axis: Axis) -> u64 {
    match axis {
        Axis::Columns => 0,
        Axis::Rows => 1,
    }
}

fn get_axis(f: &In<'_>) -> Result<Axis, Error> {
    match f.varint(AXIS)? {
        0 => Ok(Axis::Columns),
        1 => Ok(Axis::Rows),
        _ => Err(f.invalid(AXIS)),
    }
}

fn toward_wire(toward: Toward) -> u64 {
    match toward {
        Toward::Side(side) => side_wire(side),
        Toward::Next => 4,
        Toward::Previous => 5,
    }
}

fn get_toward(f: &In<'_>) -> Result<Toward, Error> {
    match f.varint(TOWARD)? {
        4 => Ok(Toward::Next),
        5 => Ok(Toward::Previous),
        n => usize::try_from(n)
            .ok()
            .and_then(|i| SIDES.get(i).copied())
            .map(Toward::Side)
            .ok_or_else(|| f.invalid(TOWARD)),
    }
}

fn index_wire(index: usize) -> u64 {
    u64::try_from(index).unwrap_or(u64::MAX)
}

fn get_index(f: &In<'_>) -> Result<usize, Error> {
    usize::try_from(f.varint(INDEX)?).map_err(|_| f.invalid(INDEX))
}

/// A layout and zoom, the layout as text, empty for none.
fn put_layout(out: &mut Out, layout: Option<&Layout>, zoomed: Option<BlockId>) {
    let text = layout.map(Layout::to_string).unwrap_or_default();
    out.bytes(LAYOUT, text.as_bytes());
    if let Some(block) = zoomed {
        out.uuid(ZOOMED, block.uuid());
    }
}

/// The layout field; `None` when empty.
fn get_layout(f: &In<'_>) -> Result<Option<Layout>, Error> {
    let text = f.string(LAYOUT)?;
    if text.is_empty() {
        return Ok(None);
    }
    text.parse().map(Some).map_err(|_| f.invalid(LAYOUT))
}

mod kind {
    pub const SESSION_CREATED: u64 = 1;
    pub const SESSION_CLOSED: u64 = 2;
    pub const WINDOW_CREATED: u64 = 3;
    pub const WINDOW_CLOSED: u64 = 4;
    pub const BLOCK_CREATED: u64 = 5;
    pub const BLOCK_RESIZED: u64 = 6;
    pub const BLOCK_CLOSED: u64 = 7;
    pub const CLIENT_CONNECTED: u64 = 8;
    pub const CLIENT_DISCONNECTED: u64 = 9;
    pub const ATTACHED: u64 = 10;
    pub const DETACHED: u64 = 11;
    pub const LEASE_CHANGED: u64 = 12;
    pub const BLOCK_STATUS: u64 = 13;
    pub const PWD_CHANGED: u64 = 14;
    pub const TITLE_CHANGED: u64 = 15;
    pub const PROGRAM_EXITED: u64 = 16;
    pub const BELL: u64 = 17;
    pub const PROGRESS_CHANGED: u64 = 18;
    pub const NOTIFICATION: u64 = 19;
    pub const PROCESS_CHANGED: u64 = 20;
    pub const SESSION_RENAMED: u64 = 21;
    pub const WINDOW_RENAMED: u64 = 22;
    pub const BLOCK_RENAMED: u64 = 23;
    pub const CLIENT_RENAMED: u64 = 24;
    pub const LAYOUT_CHANGED: u64 = 25;
    pub const CLIENT_CONNECTION_CHANGED: u64 = 26;
    pub const CLIPBOARD_WRITTEN: u64 = 27;
    pub const STATUS_REMOVED: u64 = 28;
    pub const ACTIVE_WINDOW_CHANGED: u64 = 29;
    pub const CONFIG_RELOADED: u64 = 30;
    pub const WINDOW_MOVED: u64 = 31;
    pub const FOCUS_CHANGED: u64 = 32;
    pub const GRANT_CHANGED: u64 = 33;
    pub const TAILSCALE_STATUS_CHANGED: u64 = 34;
    pub const SHARE_CHANGED: u64 = 35;
    pub const FLOATS_CHANGED: u64 = 36;
    pub const PORTS_CHANGED: u64 = 37;
    pub const KEYMAP_CHANGED: u64 = 38;
    pub const PLUGIN_EVENT: u64 = 39;
}

fn put_event(out: &mut Out, event: &Event) {
    use Event as E;
    match *event {
        E::SessionCreated { session } => {
            out.varint(KIND, kind::SESSION_CREATED)
                .uuid(SESSION, session.uuid());
        }
        E::SessionClosed { session } => {
            out.varint(KIND, kind::SESSION_CLOSED)
                .uuid(SESSION, session.uuid());
        }
        E::WindowCreated { window, session } => {
            out.varint(KIND, kind::WINDOW_CREATED)
                .uuid(WINDOW, window.uuid())
                .uuid(SESSION, session.uuid());
        }
        E::WindowClosed { window } => {
            out.varint(KIND, kind::WINDOW_CLOSED)
                .uuid(WINDOW, window.uuid());
        }
        E::FocusChanged { window, block } => {
            out.varint(KIND, kind::FOCUS_CHANGED)
                .uuid(WINDOW, window.uuid());
            if let Some(block) = block {
                out.uuid(BLOCK, block.uuid());
            }
        }
        E::GrantChanged {
            block,
            client,
            until,
        } => {
            out.varint(KIND, kind::GRANT_CHANGED)
                .uuid(BLOCK, block.uuid())
                .uuid(CLIENT, client.uuid());
            if let Some(until) = until {
                out.varint(UNTIL, until);
            }
        }
        E::ShareChanged {
            session,
            client,
            until,
        } => {
            out.varint(KIND, kind::SHARE_CHANGED)
                .uuid(SESSION, session.uuid())
                .uuid(CLIENT, client.uuid());
            if let Some(until) = until {
                out.varint(UNTIL, until);
            }
        }
        E::WindowMoved { window, index } => {
            out.varint(KIND, kind::WINDOW_MOVED)
                .uuid(WINDOW, window.uuid())
                .varint(INDEX, index_wire(index));
        }
        E::ActiveWindowChanged { session, window } => {
            out.varint(KIND, kind::ACTIVE_WINDOW_CHANGED)
                .uuid(SESSION, session.uuid());
            if let Some(window) = window {
                out.uuid(WINDOW, window.uuid());
            }
        }
        E::BlockCreated {
            block,
            window,
            size,
        } => {
            let o = out
                .varint(KIND, kind::BLOCK_CREATED)
                .uuid(BLOCK, block.uuid())
                .uuid(WINDOW, window.uuid());
            put_size(o, size);
        }
        E::BlockResized { block, size } => {
            put_size(
                out.varint(KIND, kind::BLOCK_RESIZED)
                    .uuid(BLOCK, block.uuid()),
                size,
            );
        }
        E::BlockClosed { block } => {
            out.varint(KIND, kind::BLOCK_CLOSED)
                .uuid(BLOCK, block.uuid());
        }
        E::ClientConnected {
            client,
            ref principal,
        } => {
            let o = out
                .varint(KIND, kind::CLIENT_CONNECTED)
                .uuid(CLIENT, client.uuid());
            if let Some(principal) = principal {
                put_principal(o, principal);
            }
        }
        E::ClientDisconnected { client } => {
            out.varint(KIND, kind::CLIENT_DISCONNECTED)
                .uuid(CLIENT, client.uuid());
        }
        E::ClientConnectionChanged {
            client,
            ref principal,
            transport,
        } => {
            let o = out
                .varint(KIND, kind::CLIENT_CONNECTION_CHANGED)
                .uuid(CLIENT, client.uuid())
                .varint(TRANSPORT, transport_wire(transport));
            put_principal(o, principal);
        }
        E::Attached { client, block } => {
            out.varint(KIND, kind::ATTACHED)
                .uuid(CLIENT, client.uuid())
                .uuid(BLOCK, block.uuid());
        }
        E::Detached { client, block } => {
            out.varint(KIND, kind::DETACHED)
                .uuid(CLIENT, client.uuid())
                .uuid(BLOCK, block.uuid());
        }
        E::LeaseChanged { block, holder } => {
            out.varint(KIND, kind::LEASE_CHANGED)
                .uuid(BLOCK, block.uuid());
            if let Some(holder) = holder {
                out.uuid(HOLDER, holder.uuid());
            }
        }
        E::BlockStatus { block } => {
            out.varint(KIND, kind::BLOCK_STATUS)
                .uuid(BLOCK, block.uuid());
        }
        E::PwdChanged { block } => {
            out.varint(KIND, kind::PWD_CHANGED)
                .uuid(BLOCK, block.uuid());
        }
        E::TitleChanged { block } => {
            out.varint(KIND, kind::TITLE_CHANGED)
                .uuid(BLOCK, block.uuid());
        }
        E::ProgramExited { block, status } => {
            let o = out
                .varint(KIND, kind::PROGRAM_EXITED)
                .uuid(BLOCK, block.uuid());
            match status {
                ExitStatus::Code(code) => o.varint(EXIT, code.cast_unsigned().into()),
                ExitStatus::Signal(signal) => o.varint(SIGNAL, signal.cast_unsigned().into()),
            };
        }
        E::Bell { block } => {
            out.varint(KIND, kind::BELL).uuid(BLOCK, block.uuid());
        }
        E::ProgressChanged { block, progress } => {
            put_progress(
                out.varint(KIND, kind::PROGRESS_CHANGED)
                    .uuid(BLOCK, block.uuid()),
                progress,
            );
        }
        E::Notification {
            block,
            ref title,
            ref body,
        } => {
            out.varint(KIND, kind::NOTIFICATION)
                .uuid(BLOCK, block.uuid())
                .bytes(TITLE, title.as_bytes())
                .bytes(BODY, body.as_bytes());
        }
        E::ConfigReloaded => {
            out.varint(KIND, kind::CONFIG_RELOADED);
        }
        E::TailscaleStatusChanged { state, ref node } => {
            out.varint(KIND, kind::TAILSCALE_STATUS_CHANGED)
                .varint(TAILSCALE, tailscale_wire(state));
            if let Some(node) = node {
                out.bytes(NAME, node.as_bytes());
            }
        }
        E::ClipboardWritten { block, selection } => {
            out.varint(KIND, kind::CLIPBOARD_WRITTEN)
                .uuid(BLOCK, block.uuid())
                .varint(SELECTION, selection_wire(selection));
        }
        E::PluginEvent {
            block,
            ref name,
            ref value,
        } => {
            out.varint(KIND, kind::PLUGIN_EVENT)
                .uuid(BLOCK, block.uuid())
                .bytes(NAME, name.as_bytes())
                .bytes(BODY, value.as_bytes());
        }
        E::StatusRemoved { block, ref id } => {
            out.varint(KIND, kind::STATUS_REMOVED)
                .uuid(BLOCK, block.uuid())
                .bytes(STATUS, id.as_bytes());
        }
        E::PortsChanged { block } => {
            out.varint(KIND, kind::PORTS_CHANGED)
                .uuid(BLOCK, block.uuid());
        }
        E::KeymapChanged { hash, count } => {
            out.varint(KIND, kind::KEYMAP_CHANGED)
                .varint(KEYMAP_HASH, hash)
                .varint(KEYMAP_COUNT, u64::from(count));
        }
        E::ProcessChanged {
            block,
            pid,
            ref name,
        } => {
            out.varint(KIND, kind::PROCESS_CHANGED)
                .uuid(BLOCK, block.uuid())
                .varint(PID, pid.into())
                .bytes(NAME, name.as_bytes());
        }
        E::SessionRenamed { session, ref name } => {
            renamed(out, kind::SESSION_RENAMED, EntityId::Session(session), name);
        }
        E::WindowRenamed { window, ref name } => {
            renamed(out, kind::WINDOW_RENAMED, EntityId::Window(window), name);
        }
        E::BlockRenamed { block, ref name } => {
            renamed(out, kind::BLOCK_RENAMED, EntityId::Block(block), name);
        }
        E::ClientRenamed { client, ref name } => {
            renamed(out, kind::CLIENT_RENAMED, EntityId::Client(client), name);
        }
        E::LayoutChanged {
            window,
            ref layout,
            zoomed,
        } => {
            let out = out
                .varint(KIND, kind::LAYOUT_CHANGED)
                .uuid(WINDOW, window.uuid());
            put_layout(out, layout.as_ref(), zoomed);
        }
        E::FloatsChanged { window, ref floats } => {
            out.varint(KIND, kind::FLOATS_CHANGED)
                .uuid(WINDOW, window.uuid())
                .bytes(FLOATS, floats_text(floats).as_bytes());
        }
    }
}

fn renamed(out: &mut Out, kind: u64, target: EntityId, name: &str) {
    put_target(out.varint(KIND, kind), target).bytes(NAME, name.as_bytes());
}

/// The wire number of `state`, as [`TAILSCALE`] says.
const fn tailscale_wire(state: TailscaleState) -> u64 {
    match state {
        TailscaleState::Running => 1,
        TailscaleState::NeedsLogin => 2,
        TailscaleState::Stopped => 3,
        TailscaleState::Other => 4,
    }
}

fn put_progress(out: &mut Out, progress: Progress) {
    let (state, percent) = match progress {
        Progress::Cleared => (0, None),
        Progress::Normal(p) => (1, Some(p)),
        Progress::Error(p) => (2, Some(p)),
        Progress::Indeterminate => (3, None),
        Progress::Paused(p) => (4, Some(p)),
    };
    out.varint(PROGRESS, state);
    if let Some(percent) = percent {
        out.varint(PERCENT, percent.into());
    }
}

/// A percentage is at most 100; a state that has one needs it.
fn get_progress(f: &In<'_>) -> Result<Progress, Error> {
    let percent = || {
        u8::try_from(f.varint(PERCENT)?)
            .ok()
            .filter(|p| *p <= 100)
            .ok_or_else(|| f.invalid(PERCENT))
    };
    Ok(match f.varint(PROGRESS)? {
        0 => Progress::Cleared,
        1 => Progress::Normal(percent()?),
        2 => Progress::Error(percent()?),
        3 => Progress::Indeterminate,
        4 => Progress::Paused(percent()?),
        _ => return Err(f.invalid(PROGRESS)),
    })
}

/// An exit code or a signal, whichever is present; a value is 32 bits.
fn get_exit(f: &In<'_>) -> Result<ExitStatus, Error> {
    let bits = |id| {
        u32::try_from(f.varint(id)?)
            .map(u32::cast_signed)
            .map_err(|_| f.invalid(id))
    };
    match f.opt(EXIT, |_, id| bits(id))? {
        Some(code) => Ok(ExitStatus::Code(code)),
        None => bits(SIGNAL).map(ExitStatus::Signal),
    }
}

fn get_event(f: &In<'_>) -> Result<Event, Error> {
    use Event as E;
    Ok(match f.varint(KIND)? {
        kind::SESSION_CREATED => E::SessionCreated {
            session: session(f, SESSION)?,
        },
        kind::SESSION_CLOSED => E::SessionClosed {
            session: session(f, SESSION)?,
        },
        kind::WINDOW_CREATED => E::WindowCreated {
            window: window(f, WINDOW)?,
            session: session(f, SESSION)?,
        },
        kind::WINDOW_CLOSED => E::WindowClosed {
            window: window(f, WINDOW)?,
        },
        kind::FOCUS_CHANGED => E::FocusChanged {
            window: window(f, WINDOW)?,
            block: f.opt(BLOCK, block)?,
        },
        kind::GRANT_CHANGED => E::GrantChanged {
            block: block(f, BLOCK)?,
            client: client(f, CLIENT)?,
            until: f.opt(UNTIL, In::varint)?,
        },
        kind::SHARE_CHANGED => E::ShareChanged {
            session: session(f, SESSION)?,
            client: client(f, CLIENT)?,
            until: f.opt(UNTIL, In::varint)?,
        },
        kind::WINDOW_MOVED => E::WindowMoved {
            window: window(f, WINDOW)?,
            index: get_index(f)?,
        },
        kind::ACTIVE_WINDOW_CHANGED => E::ActiveWindowChanged {
            session: session(f, SESSION)?,
            window: f.opt(WINDOW, window)?,
        },
        kind::BLOCK_CREATED => E::BlockCreated {
            block: block(f, BLOCK)?,
            window: window(f, WINDOW)?,
            size: get_size(f)?,
        },
        kind::BLOCK_RESIZED => E::BlockResized {
            block: block(f, BLOCK)?,
            size: get_size(f)?,
        },
        kind::BLOCK_CLOSED => E::BlockClosed {
            block: block(f, BLOCK)?,
        },
        kind::CLIENT_CONNECTED => E::ClientConnected {
            client: client(f, CLIENT)?,
            // An older server sends none.
            principal: f.opt(PRINCIPAL, principal)?,
        },
        kind::CLIENT_DISCONNECTED => E::ClientDisconnected {
            client: client(f, CLIENT)?,
        },
        kind::CONFIG_RELOADED => E::ConfigReloaded,
        kind::TAILSCALE_STATUS_CHANGED => E::TailscaleStatusChanged {
            state: match f.varint(TAILSCALE)? {
                1 => TailscaleState::Running,
                2 => TailscaleState::NeedsLogin,
                3 => TailscaleState::Stopped,
                // A state a newer server names is still "some other state".
                _ => TailscaleState::Other,
            },
            node: f.opt(NAME, In::string)?,
        },
        kind::CLIPBOARD_WRITTEN => E::ClipboardWritten {
            block: block(f, BLOCK)?,
            selection: selection(f)?,
        },
        kind::PLUGIN_EVENT => E::PluginEvent {
            block: block(f, BLOCK)?,
            name: f.string(NAME)?,
            value: f.string(BODY)?,
        },
        kind::STATUS_REMOVED => E::StatusRemoved {
            block: block(f, BLOCK)?,
            id: f.string(STATUS)?,
        },
        kind::CLIENT_CONNECTION_CHANGED => E::ClientConnectionChanged {
            client: client(f, CLIENT)?,
            principal: principal(f, PRINCIPAL)?,
            transport: transport(f, TRANSPORT)?,
        },
        kind::ATTACHED => E::Attached {
            client: client(f, CLIENT)?,
            block: block(f, BLOCK)?,
        },
        kind::DETACHED => E::Detached {
            client: client(f, CLIENT)?,
            block: block(f, BLOCK)?,
        },
        kind::LEASE_CHANGED => E::LeaseChanged {
            block: block(f, BLOCK)?,
            holder: f.opt(HOLDER, client)?,
        },
        kind::BLOCK_STATUS => E::BlockStatus {
            block: block(f, BLOCK)?,
        },
        kind::PWD_CHANGED => E::PwdChanged {
            block: block(f, BLOCK)?,
        },
        kind::TITLE_CHANGED => E::TitleChanged {
            block: block(f, BLOCK)?,
        },
        kind::PROGRAM_EXITED => E::ProgramExited {
            block: block(f, BLOCK)?,
            status: get_exit(f)?,
        },
        kind::BELL => E::Bell {
            block: block(f, BLOCK)?,
        },
        kind::PROGRESS_CHANGED => E::ProgressChanged {
            block: block(f, BLOCK)?,
            progress: get_progress(f)?,
        },
        kind::NOTIFICATION => E::Notification {
            block: block(f, BLOCK)?,
            title: f.string(TITLE)?,
            body: f.string(BODY)?,
        },
        kind::PORTS_CHANGED => E::PortsChanged {
            block: block(f, BLOCK)?,
        },
        kind::KEYMAP_CHANGED => E::KeymapChanged {
            hash: f.varint(KEYMAP_HASH)?,
            count: u32::try_from(f.varint(KEYMAP_COUNT)?).map_err(|_| f.invalid(KEYMAP_COUNT))?,
        },
        kind::PROCESS_CHANGED => E::ProcessChanged {
            block: block(f, BLOCK)?,
            pid: u32::try_from(f.varint(PID)?).map_err(|_| f.invalid(PID))?,
            name: f.string(NAME)?,
        },
        kind::SESSION_RENAMED => E::SessionRenamed {
            session: session(f, SESSION)?,
            name: f.string(NAME)?,
        },
        kind::WINDOW_RENAMED => E::WindowRenamed {
            window: window(f, WINDOW)?,
            name: f.string(NAME)?,
        },
        kind::BLOCK_RENAMED => E::BlockRenamed {
            block: block(f, BLOCK)?,
            name: f.string(NAME)?,
        },
        kind::CLIENT_RENAMED => E::ClientRenamed {
            client: client(f, CLIENT)?,
            name: f.string(NAME)?,
        },
        kind::LAYOUT_CHANGED => E::LayoutChanged {
            window: window(f, WINDOW)?,
            layout: get_layout(f)?,
            zoomed: f.opt(ZOOMED, block)?,
        },
        kind::FLOATS_CHANGED => E::FloatsChanged {
            window: window(f, WINDOW)?,
            floats: get_floats(f)?,
        },
        _ => return Err(f.invalid(KIND)),
    })
}

fn get_floats(f: &In<'_>) -> Result<Vec<Float>, Error> {
    parse_floats(&f.string(FLOATS)?).map_err(|_| f.invalid(FLOATS))
}

mod entry {
    pub const SESSION: u64 = 1;
    pub const WINDOW: u64 = 2;
    pub const BLOCK: u64 = 3;
    pub const CLIENT: u64 = 4;
    pub const FLOATS: u64 = 5;
    pub const AGENT: u64 = 6;
    pub const KEY: u64 = 7;
}

fn put_entry(out: &mut Out, entry: &Entry) {
    match entry {
        Entry::Session {
            session,
            name,
            active,
            generated,
        } => {
            out.varint(KIND, entry::SESSION)
                .uuid(SESSION, session.uuid())
                .bytes(NAME, name.as_bytes());
            if let Some(window) = active {
                out.uuid(WINDOW, window.uuid());
            }
            if *generated {
                out.varint(GENERATED, 1);
            }
        }
        Entry::Window {
            window,
            session,
            name,
            layout,
            zoomed,
            focused,
        } => {
            let out = out
                .varint(KIND, entry::WINDOW)
                .uuid(WINDOW, window.uuid())
                .uuid(SESSION, session.uuid())
                .bytes(NAME, name.as_bytes());
            put_layout(out, layout.as_ref(), *zoomed);
            if let Some(block) = focused {
                out.uuid(FOCUSED, block.uuid());
            }
        }
        Entry::Agent { block, meta } => {
            out.varint(KIND, entry::AGENT).uuid(BLOCK, block.uuid());
            put_meta(out, meta);
        }
        Entry::LaunchKey { block, key } => {
            out.varint(KIND, entry::KEY)
                .uuid(BLOCK, block.uuid())
                .bytes(LAUNCH_KEY_ID, key.as_bytes());
        }
        Entry::Floats { window, floats } => {
            out.varint(KIND, entry::FLOATS)
                .uuid(WINDOW, window.uuid())
                .bytes(FLOATS, floats_text(floats).as_bytes());
        }
        Entry::Block {
            block,
            window,
            size,
            holder,
            title,
            name,
            owner,
            input,
            exited,
        } => {
            let o = out
                .varint(KIND, entry::BLOCK)
                .uuid(BLOCK, block.uuid())
                .uuid(WINDOW, window.uuid())
                .bytes(TITLE, title.as_bytes())
                .bytes(NAME, name.as_bytes());
            if let Some(holder) = holder {
                o.uuid(HOLDER, holder.uuid());
            }
            match owner {
                None => {}
                Some(Ownership::Client(client)) => {
                    o.uuid(OWNER, client.uuid());
                }
                Some(Ownership::Orphaned) => {
                    o.varint(ORPHANED, 1);
                }
            }
            put_input(o, *input);
            if *exited {
                o.varint(EXITED, 1);
            }
            put_size(o, *size);
        }
        Entry::Client {
            client,
            name,
            attached,
            principal,
            transport,
            showable,
        } => {
            let o = out
                .varint(KIND, entry::CLIENT)
                .uuid(CLIENT, client.uuid())
                .bytes(NAME, name.as_bytes());
            if let Some(block) = attached {
                o.uuid(BLOCK, block.uuid());
            }
            if let Some(principal) = principal {
                put_principal(o, principal);
            }
            if let Some(transport) = transport {
                o.varint(TRANSPORT, transport_wire(*transport));
            }
            if let Some(showable) = showable {
                o.varint(SHOWABLE, u64::from(*showable));
            }
        }
    }
}

fn get_entry(f: &In<'_>) -> Result<Entry, Error> {
    Ok(match f.varint(KIND)? {
        entry::SESSION => Entry::Session {
            session: session(f, SESSION)?,
            name: f.string(NAME)?,
            active: f.opt(WINDOW, window)?,
            generated: f.opt(GENERATED, In::varint)? == Some(1),
        },
        entry::WINDOW => Entry::Window {
            window: window(f, WINDOW)?,
            session: session(f, SESSION)?,
            name: f.string(NAME)?,
            // An older server sends no layout.
            layout: f.opt(LAYOUT, |_, _| get_layout(f))?.flatten(),
            zoomed: f.opt(ZOOMED, block)?,
            focused: f.opt(FOCUSED, block)?,
        },
        entry::AGENT => Entry::Agent {
            block: block(f, BLOCK)?,
            meta: get_meta(f)?.ok_or_else(|| f.invalid(AGENT))?,
        },
        entry::KEY => Entry::LaunchKey {
            block: block(f, BLOCK)?,
            key: f.string(LAUNCH_KEY_ID)?,
        },
        entry::FLOATS => Entry::Floats {
            window: window(f, WINDOW)?,
            floats: get_floats(f)?,
        },
        entry::BLOCK => Entry::Block {
            block: block(f, BLOCK)?,
            window: window(f, WINDOW)?,
            size: get_size(f)?,
            holder: f.opt(HOLDER, client)?,
            title: f.string(TITLE)?,
            // An older server sends no name.
            name: f.opt(NAME, In::string)?.unwrap_or_default(),
            owner: get_ownership(f)?,
            input: get_input(f)?,
            exited: f.opt(EXITED, In::varint)? == Some(1),
        },
        entry::CLIENT => Entry::Client {
            client: client(f, CLIENT)?,
            name: f.string(NAME)?,
            attached: f.opt(BLOCK, block)?,
            principal: f.opt(PRINCIPAL, principal)?,
            transport: f.opt(TRANSPORT, transport)?,
            showable: f.opt(SHOWABLE, In::varint)?.map(|v| v != 0),
        },
        _ => return Err(f.invalid(KIND)),
    })
}

/// An owner, or the orphaned mark; both at once is invalid.
fn get_ownership(f: &In<'_>) -> Result<Option<Ownership>, Error> {
    let owner = f.opt(OWNER, client)?;
    let orphaned = f.opt(ORPHANED, In::varint)? == Some(1);
    match (owner, orphaned) {
        (Some(_), true) => Err(f.invalid(ORPHANED)),
        (Some(owner), false) => Ok(Some(Ownership::Client(owner))),
        (None, true) => Ok(Some(Ownership::Orphaned)),
        (None, false) => Ok(None),
    }
}

const fn transport_wire(transport: Transport) -> u64 {
    match transport {
        Transport::Socket => 1,
        Transport::Datagram => 2,
    }
}

fn transport(f: &In<'_>, id: u32) -> Result<Transport, Error> {
    match f.varint(id)? {
        1 => Ok(Transport::Socket),
        2 => Ok(Transport::Datagram),
        _ => Err(f.invalid(id)),
    }
}

const fn selection_wire(selection: Selection) -> u64 {
    match selection {
        Selection::Clipboard => 1,
        Selection::Primary => 2,
    }
}

fn selection(f: &In<'_>) -> Result<Selection, Error> {
    match f.varint(SELECTION)? {
        1 => Ok(Selection::Clipboard),
        2 => Ok(Selection::Primary),
        _ => Err(f.invalid(SELECTION)),
    }
}

fn put_principal(out: &mut Out, principal: &Principal) {
    out.bytes(PRINCIPAL, principal.id().as_bytes())
        .bytes(USER, principal.user().as_bytes());
}

/// A principal's id at `id`, with its account name, which is always sent
/// beside it.
fn principal(f: &In<'_>, id: u32) -> Result<Principal, Error> {
    Principal::new(f.string(id)?, f.string(USER)?).map_err(|_| f.invalid(id))
}

impl Code {
    const fn wire(self) -> u64 {
        match self {
            Self::NotFound => 1,
            Self::MethodNotFound => 2,
            Self::LimitReached => 3,
        }
    }

    const fn from_wire(value: u64) -> Option<Self> {
        match value {
            1 => Some(Self::NotFound),
            2 => Some(Self::MethodNotFound),
            3 => Some(Self::LimitReached),
            _ => None,
        }
    }
}

impl Echo {
    const fn wire(self) -> u64 {
        match self {
            Self::Unknown => 0,
            Self::Kernel => 1,
            Self::Hidden => 2,
            Self::Program => 3,
        }
    }

    /// An unknown value is [`Echo::Unknown`], under which a client does not
    /// predict.
    const fn from_wire(value: u64) -> Self {
        match value {
            1 => Self::Kernel,
            2 => Self::Hidden,
            3 => Self::Program,
            _ => Self::Unknown,
        }
    }
}

#[cfg(test)]
mod feature_bits {
    use super::{Features, NAMES};

    /// `hi`/`lo` take a mask, not a bit number: `hi(3)` would be two bits
    /// that other features own. Every named feature is one bit, its own.
    #[test]
    fn every_named_feature_is_one_bit_no_other_has() {
        let mut seen = Features::default();
        for (feature, name) in NAMES {
            let ones = feature.bits().count_ones() + feature.high_bits().count_ones();
            assert_eq!(ones, 1, "{name} is not a single bit");
            assert_eq!(
                seen.intersection(*feature),
                Features::default(),
                "{name} reuses a bit"
            );
            seen = seen.union(*feature);
        }
    }
}

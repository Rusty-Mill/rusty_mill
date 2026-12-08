//! `own`: one long-lived connection that owns every block it launches
//! (C46), driven by one JSON request per line on stdin and answering with
//! one JSON line per answer or owner event on stdout (pack D118).
//!
//! Requests:
//! - `{"id":ID,"op":"launch","window":UUID,"cols":N,"rows":N,"program":P,"args":[..],"cwd":DIR}`,
//!   where only `window` is required; the answer carries the new `block`.
//! - `{"id":ID,"op":"close","block":UUID}`.
//! - With C75: `"env":{NAME:VALUE,…}` on a launch gives its program exactly
//!   that environment, and `"fds":N` passes it this process's descriptors
//!   3 to 3+N−1 (at most 8, Linux only), which it gets at the same numbers.
//!   Each passes once: `own` closes its own copies as soon as the launch
//!   is answered, whether it succeeded or failed, so it never holds a slot
//!   lock or keeps a pipe open past the launch.
//! - With C78: `"hold":true` on a launch keeps the block, read-only, once
//!   its program exits, until it is closed.
//! - With D691: `"key":"TEXT"` on a launch is an idempotency key (printable,
//!   at most 128 bytes): the server refuses a launch whose key is already
//!   on a block, naming it, and lists the key on that block's entries.
//! - With C76 (Linux): `{"id":ID,"op":"signal","block":UUID,"signal":S}`
//!   sends `hup`, `int`, `term`, `kill`, `stop` or `cont` to the block's
//!   program group, and `{"id":ID,"op":"release","block":UUID}` closes its
//!   PTY and waits for the program, never killing it.
//! - With C84: `{"id":ID,"op":"archive","block":UUID,"card":S,"label":S,"why":S}`
//!   archives a block whose program has exited, then closes it (card
//!   #1570); `card`, `label` and `why` are optional texts of at most 256
//!   bytes each.
//! - With C77: `"input":"owner-only"` on a launch gates its input, and
//!   `{"id":ID,"op":"grant","block":UUID,"client":UUID,"until":MS}` and
//!   `{"id":ID,"op":"revoke","block":UUID,"client":UUID}` let another client
//!   type into it until `until` (unix ms, the server's clock), or stop it.
//!
//! Answers are `{"id":ID,"ok":true,…}` or `{"id":ID,"ok":false,"error":…}`.
//! Owner events are `{"event":KIND,…}` for `program-exited`,
//! `lease-changed`, `grant-changed` and `block-closed` on the blocks it
//! owns, `input` (`block`, `client`, `seq` and the bytes as `hex`) for
//! what another client typed into an owner-only one, `lease-requested`
//! (`block`, `client`, and the asker's verified `principal` and `user`)
//! when a viewer asks for a grant, which `own` leaves to its caller to
//! answer with `grant` or not at all, `rerun-requested` (`block`, `client`,
//! `principal`, `user` and `resume`) when a client with the block's lease
//! presses re-run on an ended block of its own, which `own` leaves to its
//! caller to do through the agent's profile (D338), `reconnected`
//! after a reconnect inside the server's grace, and `lost` when the
//! connection, and with it the ownership, is gone; `own` then exits with
//! [`Exit::Unreachable`]. A `launch` in flight when the connection drops
//! may have started its program, so it ends `own` as `lost` rather than
//! being answered as failed. The end of stdin closes the connection: the
//! blocks orphan once the server's grace runs out.
//!
//! The takeover token stays inside this process and is never printed.

use std::collections::{HashMap, HashSet};
use std::io::{self, BufRead, Write};
use std::net::Shutdown;
#[cfg(unix)]
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::mpsc::{self, Sender};
use std::time::{Duration, Instant};

#[cfg(windows)]
use platform_windows::WindowsUnixStream as UnixStream;
use rusty_json::{Map, Value};
use rusty_mux_core::{BlockId, ClientId, Event, InputMode, Size, WindowId};
use rusty_mux_proto::older::Older;
use rusty_mux_proto::{
    AgentMeta, BlockSignal, Cursor, Features, Launch, Message, Program, Takeover, encode,
};
use rusty_uuid::Uuid;

use crate::conn::{Conn, connect};
use crate::{Exit, Failure, render};
use rusty_mux_client::stop::Stop;

/// What an owner connection needs from the server.
const NEEDED: Features = Features::LAUNCH
    .union(Features::OWNERSHIP)
    .union(Features::TAKEOVER)
    .union(Features::EVENT_SEQ)
    .union(Features::PROGRAM_EVENTS);

/// Asked for too, but only owner-only launches, grants and revokes need it:
/// an older server refuses those here rather than launching an open block.
const GATE: Features = Features::INPUT_GATE;

/// Asked for too, but only launches with an exact environment or passed
/// descriptors need it (C75).
const AGENT: Features = Features::AGENT_LAUNCH;

/// The first descriptor `own` passes: what it inherited above stdio.
const FIRST_FD: i32 = 3;

/// The most descriptors one launch passes (C75).
const MAX_FDS: u64 = 8;

/// How long a dropped connection is retried: inside the server's 30 s
/// grace (D44), leaving room for the last try.
const RECONNECT: Duration = Duration::from_secs(25);

/// The pause between reconnect tries.
const RETRY: Duration = Duration::from_millis(250);

/// A new block's size when a launch names none.
const DEFAULT_SIZE: (u16, u16) = (80, 24);

/// What the main loop handles, one at a time and in order.
enum Inbound {
    Line(String),
    /// Stdin ended or failed.
    End,
    /// A message on the connection of this generation.
    Frame(u64, Box<Message>),
    /// The connection of this generation ended.
    Dropped(u64),
}

/// One request read from stdin.
#[derive(Debug, PartialEq)]
enum Request {
    Launch {
        window: WindowId,
        size: Size,
        launch: Launch,
    },
    Close {
        block: BlockId,
    },
    Grant {
        block: BlockId,
        client: ClientId,
        until: u64,
    },
    Revoke {
        block: BlockId,
        client: ClientId,
    },
    Signal {
        block: BlockId,
        signal: BlockSignal,
    },
    Release {
        block: BlockId,
    },
    Archive {
        block: BlockId,
        card: Option<String>,
        label: Option<String>,
        why: Option<String>,
    },
}

impl Request {
    /// Why a server offering `offered` can't take this request, if it
    /// can't. An older server skips fields it doesn't know, so it would
    /// launch an open or unheld block in silence, and fails a message type
    /// it doesn't know: `own` refuses instead.
    fn unsupported(&self, offered: Features) -> Option<&'static str> {
        let lacks = |feature: Features, why| (!offered.contains(feature)).then_some(why);
        match self {
            Self::Launch { launch, .. } => {
                let gate = launch.input == InputMode::OwnerOnly;
                gate.then(|| lacks(GATE, NO_GATE))
                    .flatten()
                    .or_else(|| {
                        launch
                            .hold
                            .then(|| lacks(Features::HOLD, NO_HOLD))
                            .flatten()
                    })
                    .or_else(|| {
                        launch
                            .key
                            .is_some()
                            .then(|| lacks(Features::LAUNCH_KEY, NO_KEY))
                            .flatten()
                    })
                    .or_else(|| {
                        launch
                            .agent
                            .is_some()
                            .then(|| lacks(Features::AGENT_META, NO_META))
                            .flatten()
                    })
            }
            Self::Grant { .. } | Self::Revoke { .. } => lacks(GATE, NO_GATE),
            Self::Close { .. } => None,
            Self::Signal { .. } | Self::Release { .. } => {
                lacks(Features::SIGNAL_RELEASE, NO_SIGNAL)
            }
            Self::Archive { .. } => lacks(Features::ARCHIVE, NO_ARCHIVE),
        }
    }

    /// Whether it needs [`Features::AGENT_LAUNCH`].
    fn agent(&self) -> bool {
        matches!(self, Self::Launch { launch, .. } if launch.env.is_some() || launch.fds > 0)
    }
}

const NO_GATE: &str = "the server cannot gate input";
const NO_HOLD: &str = "the server cannot hold a block after its program exits";
const NO_META: &str = "the server cannot record an agent, role and card on a block";
const NO_KEY: &str = "the server cannot take a launch key";
const NO_SIGNAL: &str = "the server cannot signal or release a block";
const NO_ARCHIVE: &str = "the server cannot archive a block";

/// A request sent and not yet answered, with the caller's id.
struct Pending {
    id: Value,
    launch: bool,
    /// The descriptors the launch passed, held only to be closed when it
    /// is answered or lost, by drop.
    _passed: Vec<Fd>,
}

/// One inherited descriptor `own` owns until a launch passes it. None
/// exist off Linux.
#[cfg(target_os = "linux")]
type Fd = std::os::fd::OwnedFd;
#[cfg(not(target_os = "linux"))]
enum Fd {}

/// The current connection: the write half, and what taking it over needs.
struct Link {
    stream: UnixStream,
    client: ClientId,
    token: Uuid,
    generation: u64,
    /// What the server granted this connection; a reconnect may reach an
    /// upgraded or older one.
    features: Features,
}

/// Runs `own` against the server at `socket`, reading requests from
/// `input` and writing answers and events to `out`, until `input` ends
/// ([`Exit::Ok`]) or the ownership is lost ([`Exit::Unreachable`]).
pub(crate) fn run(
    socket: &Path,
    input: impl BufRead + Send + 'static,
    out: &mut dyn Write,
) -> Result<Exit, Failure> {
    // Before this process opens anything that could take their numbers.
    let inherited = Inherited::now();
    let (tx, rx) = mpsc::channel();
    let (link, cursor) = open(socket, None, None, 0, &tx)?;
    read_lines(input, tx.clone());
    let mut owner = Owner {
        socket,
        tx,
        out,
        link,
        cursor,
        pending: HashMap::new(),
        owned: HashSet::new(),
        next_req: 1,
        inherited,
    };
    // The loop holds a sender, so the channel never disconnects.
    while let Ok(inbound) = rx.recv() {
        match inbound {
            Inbound::Line(line) => owner.request(&line)?,
            Inbound::End => {
                owner.close();
                return Ok(Exit::Ok);
            }
            Inbound::Frame(generation, message) if generation == owner.link.generation => {
                owner.answer(*message)?;
            }
            Inbound::Dropped(generation) if generation == owner.link.generation => {
                if !owner.reconnect()? {
                    owner.print(&event("lost", []))?;
                    return Ok(Exit::Unreachable);
                }
            }
            // From a connection already replaced.
            Inbound::Frame(..) | Inbound::Dropped(_) => {}
        }
    }
    Ok(Exit::Ok)
}

struct Owner<'a> {
    socket: &'a Path,
    tx: Sender<Inbound>,
    out: &'a mut dyn Write,
    link: Link,
    /// The last event seen, to resume from after a reconnect.
    cursor: Option<Cursor>,
    pending: HashMap<u64, Pending>,
    owned: HashSet<BlockId>,
    next_req: u64,
    inherited: Inherited,
}

impl Owner<'_> {
    fn print(&mut self, line: &str) -> Result<(), Failure> {
        writeln!(self.out, "{line}")
            .and_then(|()| self.out.flush())
            .map_err(|e| Failure::Failed(format!("writing output: {e}")))
    }

    /// Sends the request on `line`, or answers it as refused if it does
    /// not parse.
    fn request(&mut self, line: &str) -> Result<(), Failure> {
        if line.trim().is_empty() {
            return Ok(());
        }
        let (id, request) = match parse(line) {
            Ok(parsed) => parsed,
            Err((id, why)) => return self.print(&failed(id, &why)),
        };
        let fds = match &request {
            Request::Launch { launch, .. } => launch.fds,
            _ => 0,
        };
        // Taken first, so a launch refused here closes them too.
        let passed = match self.inherited.take(fds) {
            Ok(passed) => passed,
            Err(why) => return self.print(&failed(id, &why)),
        };
        if let Some(why) = request.unsupported(self.link.features) {
            return self.print(&failed(id, why));
        }
        if request.agent() && !self.link.features.contains(AGENT) {
            return self.print(&failed(id, "the server cannot launch agents"));
        }
        let req = self.next_req;
        self.next_req += 1;
        let (message, launch) = match request {
            Request::Launch {
                window,
                size,
                launch,
            } => (
                Message::CreateBlock {
                    req,
                    window,
                    size,
                    launch,
                },
                true,
            ),
            Request::Close { block } => (Message::CloseBlock { req, block }, false),
            Request::Grant {
                block,
                client,
                until,
            } => (
                Message::GrantLease {
                    req,
                    block,
                    client,
                    until,
                },
                false,
            ),
            Request::Revoke { block, client } => {
                (Message::RevokeLease { req, block, client }, false)
            }
            Request::Signal { block, signal } => {
                (Message::SignalBlock { req, block, signal }, false)
            }
            Request::Release { block } => (Message::ReleaseBlock { req, block }, false),
            Request::Archive {
                block,
                card,
                label,
                why,
            } => (
                Message::ArchiveBlock {
                    req,
                    block,
                    card,
                    label,
                    why,
                },
                false,
            ),
        };
        // A failed write shows as the connection dropping, which the
        // reader reports; the request is then pending like any other.
        let _ = send_passing(&mut self.link.stream, &message, &passed);
        self.pending.insert(
            req,
            Pending {
                id,
                launch,
                _passed: passed,
            },
        );
        Ok(())
    }

    /// Prints the answer or owner event `message` carries, if any.
    fn answer(&mut self, message: Message) -> Result<(), Failure> {
        match message {
            Message::Done { req, created } => {
                let Some(pending) = self.pending.remove(&req) else {
                    return Ok(());
                };
                let block = created.filter(|_| pending.launch);
                if let Some(block) = block {
                    self.owned.insert(BlockId::from_uuid(block));
                }
                let block = block.map(|b| ("block", Value::from(b.to_string())));
                self.print(&answered(pending.id, block))
            }
            Message::Failed { req, reason, .. } => match self.pending.remove(&req) {
                Some(pending) => self.print(&failed(pending.id, &reason)),
                None => Ok(()),
            },
            Message::Event { seq, event } => {
                if let (Some(seq), Some(cursor)) = (seq, self.cursor.as_mut()) {
                    cursor.seq = seq;
                }
                self.owner_event(&event)
            }
            Message::InputBatch {
                block,
                client,
                seq,
                data,
            } => self.print(&event(
                "input",
                [
                    ("block", Value::from(block.to_string())),
                    ("client", Value::from(client.to_string())),
                    ("seq", Value::from(seq)),
                    ("hex", Value::from(hex(&data))),
                ],
            )),
            Message::LeaseRequested {
                block,
                client,
                principal,
            } => self.print(&event(
                "lease-requested",
                [
                    ("block", Value::from(block.to_string())),
                    ("client", Value::from(client.to_string())),
                    ("principal", Value::from(principal.id())),
                    ("user", Value::from(principal.user())),
                ],
            )),
            Message::RerunRequested {
                block,
                client,
                principal,
                resume,
                ..
            } => self.print(&event(
                "rerun-requested",
                [
                    ("block", Value::from(block.to_string())),
                    ("client", Value::from(client.to_string())),
                    ("principal", Value::from(principal.id())),
                    ("user", Value::from(principal.user())),
                    ("resume", Value::from(resume)),
                ],
            )),
            _ => Ok(()),
        }
    }

    /// Prints `event` if it concerns a block this connection owns.
    fn owner_event(&mut self, event: &Event) -> Result<(), Failure> {
        let (block, closed) = match *event {
            Event::ProgramExited { block, .. }
            | Event::LeaseChanged { block, .. }
            | Event::GrantChanged { block, .. } => (block, false),
            Event::BlockClosed { block } => (block, true),
            _ => return Ok(()),
        };
        let owned = match closed {
            true => self.owned.remove(&block),
            false => self.owned.contains(&block),
        };
        if !owned {
            return Ok(());
        }
        self.print(&render::owner_event_line(event))
    }

    /// Takes the client over on a new connection within the grace.
    /// `false` when the ownership is lost: a launch was in flight, or no
    /// connection took the client over in time.
    fn reconnect(&mut self) -> Result<bool, Failure> {
        if self.pending.values().any(|p| p.launch) {
            return Ok(false);
        }
        let lost: Vec<Pending> = self.pending.drain().map(|(_, p)| p).collect();
        for pending in lost {
            self.print(&failed(pending.id, "connection lost"))?;
        }
        let takeover = Takeover {
            client: self.link.client,
            token: self.link.token,
        };
        let generation = self.link.generation + 1;
        let deadline = Instant::now() + RECONNECT;
        while Instant::now() < deadline {
            let Ok((link, cursor)) = open(
                self.socket,
                Some(takeover),
                self.cursor,
                generation,
                &self.tx,
            ) else {
                std::thread::sleep(RETRY);
                continue;
            };
            if link.client != takeover.client {
                // A client of its own: the old one, and what it owned, is gone.
                let _ = link.stream.shutdown(Shutdown::Both);
                return Ok(false);
            }
            let resumed = cursor.is_some() && cursor == self.cursor;
            self.link = link;
            self.cursor = cursor;
            self.print(&event("reconnected", [("resumed", Value::Bool(resumed))]))?;
            return Ok(true);
        }
        Ok(false)
    }

    /// Ends the connection; the server keeps the client for its grace.
    fn close(&mut self) {
        let _ = self.link.stream.shutdown(Shutdown::Both);
    }
}

/// Connects, says Hello, and starts a thread passing the connection's
/// messages to `tx` as `generation`'s. The link and the Welcome's cursor.
fn open(
    socket: &Path,
    takeover: Option<Takeover>,
    resume: Option<Cursor>,
    generation: u64,
    tx: &Sender<Inbound>,
) -> Result<(Link, Option<Cursor>), Failure> {
    let stream = connect(socket, &Stop::default())?;
    let mut conn = Conn::new(stream.try_clone()?, Stop::default());
    // HOLD, SIGNAL_RELEASE and ARCHIVE are asked for too; without them,
    // `own` refuses a held launch, a signal, a release and an archive itself.
    let asked = NEEDED
        .union(GATE)
        .union(AGENT)
        .union(Features::HOLD)
        .union(Features::AGENT_META)
        .union(Features::LAUNCH_KEY)
        .union(Features::SIGNAL_RELEASE)
        .union(Features::LEASE_REQUESTS)
        .union(Features::RERUN_REQUESTS)
        .union(Features::ARCHIVE);
    conn.send(&Message::Hello {
        lazy_images: false,
        version: Some(rusty_mux_proto::VERSION.into()),
        features: asked,
        resume,
        takeover,
    })?;
    let Message::Welcome {
        lazy_images: false,
        version,
        features,
        client,
        cursor,
        token,
    } = conn.recv()?
    else {
        return Err(Failure::Failed("expected Welcome".into()));
    };
    // Once per connection: a reconnect may reach an upgraded server.
    if let Some(older) = Older::check(asked, features, version.as_deref()) {
        eprintln!("rusty-mux-ctl: {}", older.line("the server"));
    }
    if !features.contains(NEEDED) {
        return Err(Failure::Failed(format!(
            "the server cannot own blocks: needs feature bits {:#x}",
            NEEDED.bits()
        )));
    }
    let token = token.ok_or_else(|| Failure::Failed("the server sent no takeover token".into()))?;
    let tx = tx.clone();
    std::thread::spawn(move || {
        loop {
            match conn.recv() {
                Ok(message) => {
                    if tx
                        .send(Inbound::Frame(generation, Box::new(message)))
                        .is_err()
                    {
                        return;
                    }
                }
                Err(_) => {
                    let _ = tx.send(Inbound::Dropped(generation));
                    return;
                }
            }
        }
    });
    let link = Link {
        stream,
        client,
        token,
        generation,
        features,
    };
    Ok((link, cursor))
}

/// Passes each line of `input` to `tx`, then [`Inbound::End`].
fn read_lines(input: impl BufRead + Send + 'static, tx: Sender<Inbound>) {
    std::thread::spawn(move || {
        for line in input.lines() {
            let Ok(line) = line else {
                break;
            };
            if tx.send(Inbound::Line(line)).is_err() {
                return;
            }
        }
        let _ = tx.send(Inbound::End);
    });
}

/// Sends `message`, passing `passed` in the same `sendmsg` as its first
/// byte, which is where the server looks (C75).
fn send_passing(stream: &mut UnixStream, message: &Message, passed: &[Fd]) -> io::Result<()> {
    let frame = encode(message).map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
    let sent = pass(stream, &frame, passed)?;
    stream.write_all(&frame[sent..])
}

/// Sends what of `frame` one `sendmsg` takes, with `passed`.
#[cfg(target_os = "linux")]
fn pass(stream: &UnixStream, frame: &[u8], passed: &[Fd]) -> io::Result<usize> {
    use std::os::fd::AsRawFd;
    if passed.is_empty() {
        return Ok(0);
    }
    let raw: Vec<i32> = passed.iter().map(AsRawFd::as_raw_fd).collect();
    rusty_libc::socket::send_with_fds(stream.as_raw_fd(), frame, &raw, 0)
        .map_err(|e| io::Error::from_raw_os_error(e.0))
}

#[cfg(not(target_os = "linux"))]
fn pass(_: &UnixStream, _: &[u8], _: &[Fd]) -> io::Result<usize> {
    Ok(0)
}

/// What `own` holds at descriptor 3+i.
enum Slot {
    /// Nothing was open there at startup, or `own` opened it itself, such
    /// as its socket: never passed.
    Absent,
    /// Inherited, and owned until a launch passes it.
    #[cfg_attr(
        not(target_os = "linux"),
        expect(dead_code, reason = "nothing is inherited off Linux")
    )]
    Held(Fd),
    /// A launch already passed it, and `own` closed its copy.
    Passed,
}

/// Descriptors 3 to 3+[`MAX_FDS`]−1 as this process inherited them. Each
/// passes at most once, with one launch (C46 lifetime).
struct Inherited([Slot; MAX_FDS as usize]);

impl Inherited {
    /// Must run before this process opens anything that could take one of
    /// their numbers.
    #[cfg(target_os = "linux")]
    fn now() -> Self {
        use rusty_libc::fd::{F_GETFD, fcntl};
        use std::os::fd::FromRawFd;
        Self(std::array::from_fn(|i| {
            let fd = FIRST_FD + i32::try_from(i).unwrap_or(i32::MAX);
            if fcntl(fd, F_GETFD, 0).is_err() {
                return Slot::Absent;
            }
            // SAFETY: `fd` is open, was inherited, and nothing in this
            // process owns it yet; it is wrapped exactly once.
            Slot::Held(unsafe { Fd::from_raw_fd(fd) })
        }))
    }

    #[cfg(not(target_os = "linux"))]
    fn now() -> Self {
        Self(std::array::from_fn(|_| Slot::Absent))
    }

    /// Takes descriptors 3 to 3+`fds`−1 for one launch, or why not, in
    /// which case it takes none.
    fn take(&mut self, fds: u8) -> Result<Vec<Fd>, String> {
        if fds > 0 && cfg!(not(target_os = "linux")) {
            return Err("passing descriptors needs Linux".into());
        }
        let wanted = &mut self.0[..usize::from(fds)];
        for (i, slot) in wanted.iter().enumerate() {
            let fd = FIRST_FD + i32::try_from(i).unwrap_or(i32::MAX);
            match slot {
                Slot::Held(_) => {}
                Slot::Absent => return Err(format!("descriptor {fd} was not inherited")),
                Slot::Passed => return Err(format!("descriptor {fd} was already passed")),
            }
        }
        let taken = wanted
            .iter_mut()
            .filter_map(|slot| match std::mem::replace(slot, Slot::Passed) {
                Slot::Held(fd) => Some(fd),
                Slot::Absent | Slot::Passed => None,
            })
            .collect();
        Ok(taken)
    }
}

/// The request on `line` and its id, or why it is refused with the id
/// (`null` when it has none).
fn parse(line: &str) -> Result<(Value, Request), (Value, String)> {
    let value = Value::from_json_str(line).map_err(|e| (Value::Null, format!("not JSON: {e}")))?;
    let id = value.get("id").cloned().unwrap_or(Value::Null);
    let request = request(&value).map_err(|why| (id.clone(), why))?;
    Ok((id, request))
}

fn request(value: &Value) -> Result<Request, String> {
    match value.get("op").and_then(Value::as_str) {
        Some("launch") => Ok(Request::Launch {
            window: WindowId::from_uuid(uuid(value, "window")?),
            size: size(value)?,
            launch: launch(value)?,
        }),
        Some("close") => Ok(Request::Close {
            block: BlockId::from_uuid(uuid(value, "block")?),
        }),
        Some("grant") => Ok(Request::Grant {
            block: BlockId::from_uuid(uuid(value, "block")?),
            client: ClientId::from_uuid(uuid(value, "client")?),
            until: value
                .get("until")
                .and_then(Value::as_u64)
                .ok_or("`until` must be unix ms")?,
        }),
        Some("revoke") => Ok(Request::Revoke {
            block: BlockId::from_uuid(uuid(value, "block")?),
            client: ClientId::from_uuid(uuid(value, "client")?),
        }),
        Some("signal") => Ok(Request::Signal {
            block: BlockId::from_uuid(uuid(value, "block")?),
            signal: value
                .get("signal")
                .and_then(Value::as_str)
                .and_then(BlockSignal::from_name)
                .ok_or("`signal` must be hup, int, term, kill, stop or cont")?,
        }),
        Some("release") => Ok(Request::Release {
            block: BlockId::from_uuid(uuid(value, "block")?),
        }),
        Some("archive") => Ok(Request::Archive {
            block: BlockId::from_uuid(uuid(value, "block")?),
            card: text(value, "card")?,
            label: text(value, "label")?,
            why: text(value, "why")?,
        }),
        Some(op) => Err(format!("unknown op `{op}`")),
        None => Err("no `op`".into()),
    }
}

/// An optional string field; the server checks its length and content.
fn text(value: &Value, key: &str) -> Result<Option<String>, String> {
    match value.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_str()
            .map(|s| Some(s.to_owned()))
            .ok_or_else(|| format!("`{key}` must be a string")),
    }
}

fn uuid(value: &Value, key: &str) -> Result<Uuid, String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("`{key}` must be an id"))?
        .parse()
        .map_err(|_| format!("`{key}` is not an id"))
}

fn size(value: &Value) -> Result<Size, String> {
    let cells = |key: &str, default: u16| match value.get(key) {
        None => Ok(default),
        Some(n) => n
            .as_u64()
            .and_then(|n| u16::try_from(n).ok())
            .ok_or_else(|| format!("`{key}` must be a number of cells")),
    };
    let (cols, rows) = (
        cells("cols", DEFAULT_SIZE.0)?,
        cells("rows", DEFAULT_SIZE.1)?,
    );
    Size::new(cols, rows).map_err(|e| e.to_string())
}

/// An owned launch of the request's program, if it names one.
fn launch(value: &Value) -> Result<Launch, String> {
    let text = |key: &str| match value.get(key) {
        None => Ok(None),
        Some(v) => v
            .as_str()
            .map(|s| Some(s.to_owned()))
            .ok_or_else(|| format!("`{key}` must be text")),
    };
    let args = match value.get("args") {
        None => Vec::new(),
        Some(args) => args
            .as_array()
            .and_then(|a| a.iter().map(|v| v.as_str().map(str::to_owned)).collect())
            .ok_or("`args` must be a list of text")?,
    };
    let program = match text("program")? {
        Some(command) => Some(Program { command, args }),
        None if args.is_empty() => None,
        None => return Err("`args` need a `program`".into()),
    };
    let input = match text("input")?.as_deref() {
        None | Some("open") => InputMode::Open,
        Some("owner-only") => InputMode::OwnerOnly,
        Some(_) => return Err("`input` must be `open` or `owner-only`".into()),
    };
    let hold = match value.get("hold") {
        None => false,
        Some(v) => v.as_bool().ok_or("`hold` must be true or false")?,
    };
    let key = text("key")?;
    if key.as_deref().is_some_and(|k| !Launch::key_is_valid(k)) {
        return Err("`key` must be printable text of at most 128 bytes".into());
    }
    Ok(Launch {
        program,
        cwd: text("cwd")?,
        own: true,
        input,
        env: env(value)?,
        fds: match value.get("fds") {
            None => 0,
            Some(n) => n
                .as_u64()
                .filter(|n| *n <= MAX_FDS)
                .and_then(|n| u8::try_from(n).ok())
                .ok_or_else(|| format!("`fds` must be a count from 0 to {MAX_FDS}"))?,
        },
        hold,
        agent: agent_meta(value)?,
        workspace_of: None,
        block_type: None,
        key,
    })
}

/// The `agent`, `role` and `card` a launch names: all three or none.
fn agent_meta(value: &Value) -> Result<Option<AgentMeta>, String> {
    let text = |key: &str| match value.get(key) {
        None => Ok(None),
        Some(v) => v
            .as_str()
            .map(|s| Some(s.to_owned()))
            .ok_or_else(|| format!("`{key}` must be text")),
    };
    match (text("agent")?, text("role")?, text("card")?) {
        (None, None, None) => Ok(None),
        (Some(agent), Some(role), Some(card)) => {
            let meta = AgentMeta { agent, role, card };
            meta.is_valid()
                .then_some(meta)
                .ok_or_else(|| {
                    format!(
                        "`agent`, `role` and `card` must each be 1 to {} printable bytes",
                        AgentMeta::MAX_LEN
                    )
                })
                .map(Some)
        }
        _ => Err("`agent`, `role` and `card` go together".into()),
    }
}

/// The exact environment a launch names, if it names one.
fn env(value: &Value) -> Result<Option<Vec<(String, String)>>, String> {
    let Some(env) = value.get("env") else {
        return Ok(None);
    };
    let env = env.as_object().ok_or("`env` must map names to text")?;
    env.iter()
        .map(|(name, v)| {
            v.as_str()
                .map(|v| (name.clone(), v.to_owned()))
                .ok_or_else(|| format!("`env` value of `{name}` must be text"))
        })
        .collect::<Result<_, _>>()
        .map(Some)
}

/// `data` as lowercase hex, two digits a byte.
fn hex(data: &[u8]) -> String {
    data.iter().map(|b| format!("{b:02x}")).collect()
}

fn answered(id: Value, field: Option<(&str, Value)>) -> String {
    let mut map = Map::new();
    map.insert("id".into(), id);
    map.insert("ok".into(), Value::Bool(true));
    if let Some((key, value)) = field {
        map.insert(key.into(), value);
    }
    Value::Object(map).to_json_string()
}

fn failed(id: Value, why: &str) -> String {
    let mut map = Map::new();
    map.insert("id".into(), id);
    map.insert("ok".into(), Value::Bool(false));
    map.insert("error".into(), Value::from(why));
    Value::Object(map).to_json_string()
}

fn event<const N: usize>(kind: &str, fields: [(&str, Value); N]) -> String {
    let mut map = Map::new();
    map.insert("event".into(), Value::from(kind));
    for (key, value) in fields {
        map.insert(key.into(), value);
    }
    Value::Object(map).to_json_string()
}

#[cfg(test)]
mod tests;

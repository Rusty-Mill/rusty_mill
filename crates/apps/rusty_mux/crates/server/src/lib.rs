//! rusty_mux's server.
//!
//! The server owns one PTY per block and feeds its output to a server-side
//! `rusty_term_core` grid, so a client that attaches gets a snapshot of the
//! terminal (negotiated RTCP v6 checkpoint chunks), then a ready frame and
//! raw PTY bytes. Every attached client
//! parses those bytes itself; the server never re-renders. Input reaches a
//! PTY only from the client holding that block's lease ([`rusty_mux_core`]).
//!
//! Every model change is broadcast as an event. With `EVENT_SEQ` events are
//! numbered, and a client that reconnects with the last number it saw gets
//! the events it missed, if the server still holds them (the newest 4096).
//!
//! Everything runs on one thread (`rusty_tokio`'s `LocalRuntime`), so the
//! model, the grids and the client queues are plain `Rc<RefCell<_>>` state
//! and every handler sees a consistent view between awaits.
//!
//! The server runs on Linux (PTYs) and Windows (ConPTY over AF_UNIX);
//! [`serve`] reports `Unsupported` elsewhere.

pub use rusty_mux_proto::checkpoint;
#[cfg(any(target_os = "linux", windows))]
mod archive;
mod calls;

mod attribution;
#[cfg(any(target_os = "linux", windows))]
mod conn;
#[cfg(any(target_os = "linux", windows))]
mod datagram;
mod download;
#[cfg(any(target_os = "linux", windows))]
mod echo;
#[cfg(target_os = "linux")]
pub mod endpoint;
#[cfg(any(target_os = "linux", windows))]
mod forward;
#[cfg(any(target_os = "linux", windows))]
mod gitbases;
mod history;
#[cfg(any(target_os = "linux", windows))]
mod keys;

#[cfg(any(target_os = "linux", windows))]
mod audit;
mod controls;
#[cfg(target_os = "linux")]
mod enroll;
mod listing;
#[cfg(target_os = "linux")]
mod login;
#[cfg(any(target_os = "linux", windows))]
mod outbox;
#[cfg(any(target_os = "linux", windows))]
mod park;
#[cfg(any(target_os = "linux", windows))]
mod passed;
mod plugin;
#[cfg(any(target_os = "linux", windows))]
mod ports;
mod process;
#[cfg(any(target_os = "linux", windows))]
mod pty;
#[cfg(any(target_os = "linux", windows))]
mod settings;
#[cfg(target_os = "linux")]
mod shared;
#[cfg(any(target_os = "linux", windows))]
mod spool;
#[cfg(any(target_os = "linux", windows))]
mod state;
#[cfg(any(target_os = "linux", windows))]
mod store;
pub use rusty_mux_proto::style;
#[cfg(target_os = "linux")]
mod pem;
#[cfg(target_os = "linux")]
pub mod tailnet;
#[cfg(any(target_os = "linux", windows))]
mod terminal;
#[cfg(target_os = "linux")]
mod tls;
mod udp_ports;
mod upload;
#[cfg(target_os = "linux")]
mod ws;

pub use gitbases::GitBases;
pub use plugin::{PluginDef, Plugins};
use std::ffi::{OsStr, OsString};
use std::io;
use std::time::Duration;

#[cfg(any(target_os = "linux", windows))]
use rusty_mux_core::{Principal, Transport};
#[cfg(any(target_os = "linux", windows))]
use rusty_tokio::io::UnixStream;
use rusty_tokio::io::{UdpSocket, UnixListener};

pub use controls::{Controls, Limit};
pub use download::{FileId, Protected};
#[cfg(target_os = "linux")]
pub use login::{
    Limits, Login, MAX_MAP, PamGate, Reload, bind as bind_front_door, serve_login, serve_login_with,
};
#[cfg(target_os = "linux")]
pub use shared::{Sharing, Tailnet, serve_shared};
#[cfg(target_os = "linux")]
pub use tls::Tls;
pub use udp_ports::UdpPorts;

/// How the server starts each block's program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// The program run in a new block, normally the user's shell, unless
    /// the request names one.
    pub program: OsString,
    pub args: Vec<OsString>,
    /// The working directory of a new block, unless the request names one.
    pub cwd: OsString,
    /// Which console host runs a block's program on Windows; other
    /// platforms ignore it.
    pub console_host: ConsoleHost,
    /// Whether a new block starts with DEC mode 2027 (grapheme clustering)
    /// set; the config file's `server.grapheme_clustering` replaces it.
    /// Running and restored blocks keep their own mode.
    pub grapheme_clustering: bool,
    /// The config file whose `server` section replaces `program`, `args`
    /// and `cwd` (see [`rusty_mux_script::Defaults`]), read at start and on
    /// `reload-config`; `None` reads none and refuses a reload.
    pub config_file: Option<std::path::PathBuf>,
    /// The store directory sessions are saved to and restored from across
    /// restarts (C45); `None` saves nothing.
    pub state_dir: Option<std::path::PathBuf>,
    /// Files `terminal.download` never reads whatever their path: the TLS
    /// key, the tokens, the allowlist, and the config file. A shared server
    /// fills in its own as it loads them.
    pub protected: Protected,
    /// Directories whose repositories a workspace's own may borrow objects
    /// from through an alternates link (`--git-base`, D389), opened once at
    /// start and held: only the operator names them, so an agent that writes `objects/info/alternates`
    /// cannot widen what `terminal.workspace-touched-by` reads. Empty: none.
    pub git_bases: GitBases,
    /// How long a block may sit idle before its screen is parked: encoded
    /// and dropped from memory, rebuilt on its next use (C22). `None`: never.
    pub park_after: Option<std::time::Duration>,
    /// Production limits and the audit log (C23).
    pub controls: Controls,
    /// The block types the owner configured, each served by a program of
    /// its own (C66). Empty: every block is a terminal.
    pub plugins: Plugins,
}

/// The Windows console host behind each block.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ConsoleHost {
    /// Windows' ConPTY, kept selectable as the rollback.
    ConPty,
    /// Our own host, `rusty_conhost`. The default (design §9.2, Phase B).
    #[default]
    Own,
}

impl ConsoleHost {
    /// The variable that picks the host: `own` (the default when it is
    /// unset) or `conpty`.
    pub const ENV: &str = "RUSTY_CONSOLE_HOST";

    /// The host [`Self::ENV`] names. Any other value is an error, never a
    /// silent fallback to ConPTY.
    pub fn from_env() -> Result<Self, String> {
        Self::parse(std::env::var_os(Self::ENV).as_deref())
    }

    /// The host `value` names, in any case; `None` is the default.
    pub fn parse(value: Option<&OsStr>) -> Result<Self, String> {
        let Some(value) = value else {
            return Ok(Self::default());
        };
        match value.to_str().map(str::to_ascii_lowercase).as_deref() {
            Some("conpty") => Ok(Self::ConPty),
            Some("own") => Ok(Self::Own),
            _ => Err(format!(
                "{}={}: not a console host (conpty or own)",
                Self::ENV,
                value.display()
            )),
        }
    }
}

/// The server's UDP side (`--udp`): one socket for every association.
pub struct Udp {
    pub socket: UdpSocket,
    /// How long an association, and the clients on it, outlive silence.
    pub idle: Duration,
    /// A hard end for every association, however much it is heard, so a
    /// peer whose admission was withdrawn cannot keep one alive by
    /// talking. The client asks again, through whatever admitted it.
    pub life: Option<Duration>,
}

/// Accepts clients on `listener` until accepting fails, then stops as
/// [`serve_until`] does. Must run inside a `rusty_tokio` `LocalRuntime`,
/// because connection and PTY tasks are spawned with `spawn_local`.
///
/// The server has no authentication, so only peers running as this
/// process's user are served (the effective uid on Linux, the token's user
/// SID on Windows); any other connection is closed at once. This holds
/// whatever the socket file's permissions are.
#[cfg(any(target_os = "linux", windows))]
pub async fn serve(listener: UnixListener, config: Config) -> io::Result<()> {
    serve_for(
        listener,
        config,
        None,
        peer_check,
        None,
        None,
        std::future::pending(),
    )
    .await
}

/// [`serve`], and offers clients `DATAGRAM`: each may then move its
/// connections onto an association on `udp`. Ends when accepting or
/// receiving fails.
#[cfg(any(target_os = "linux", windows))]
pub async fn serve_udp(listener: UnixListener, config: Config, udp: Udp) -> io::Result<()> {
    serve_for(
        listener,
        config,
        Some(udp),
        peer_check,
        None,
        None,
        std::future::pending(),
    )
    .await
}

/// [`serve`], or [`serve_udp`] when `udp` is given, until `stop` resolves:
/// a clean stop. Either way it ends, every block's program is ended, and
/// every console we host ([`ConsoleHost::Own`]) is hung up; the call
/// returns once each has shut down or 6 s have passed, whichever is first,
/// logging if one had not. A console that has shut down has closed and
/// tried to end each client still attached, 5 s after CTRL_CLOSE; one it
/// could not open or end may still run. Dropping the
/// future instead stops nothing: the tasks it spawned on the runtime keep
/// serving connected clients and their blocks until the runtime itself is
/// dropped, which ends the programs without that wait.
#[cfg(any(target_os = "linux", windows))]
pub async fn serve_until(
    listener: UnixListener,
    config: Config,
    udp: Option<Udp>,
    stop: impl Future<Output = ()>,
) -> io::Result<()> {
    serve_for(listener, config, udp, peer_check, None, None, stop).await
}

/// [`serve_until`], also ending cleanly once the server has had no block
/// and no client for `idle` (C69 `--idle-exit`); it never ends while a
/// block lives.
#[cfg(any(target_os = "linux", windows))]
pub async fn serve_until_idle(
    listener: UnixListener,
    config: Config,
    udp: Option<Udp>,
    idle: Duration,
    stop: impl Future<Output = ()>,
) -> io::Result<()> {
    serve_for(listener, config, udp, peer_check, Some(idle), None, stop).await
}

/// [`serve_until`] for an account's server behind login mode's front
/// door: a peer running as `forwarder` (the front door's uid) is served
/// only after a [`login::forward`] preface, and as the principal it names;
/// any other peer as before.
#[cfg(target_os = "linux")]
pub async fn serve_forwarded(
    listener: UnixListener,
    config: Config,
    forwarder: u32,
    udp: Option<Udp>,
    stop: impl Future<Output = ()>,
) -> io::Result<()> {
    let owner = rusty_libc::process::geteuid();
    let allowed = move |stream: &UnixStream| {
        let uid = stream.peer_cred()?.uid();
        Ok(if uid == forwarder {
            Peer::Forwarded
        } else if uid == owner {
            Peer::Allowed
        } else {
            Peer::Refused(format!("uid {uid}"))
        })
    };
    serve_for(listener, config, udp, allowed, None, None, stop).await
}

/// The principal every client of this server has: its own user, the only
/// peer [`peer_check`] lets in.
#[cfg(target_os = "linux")]
fn owner() -> io::Result<Principal> {
    let uid = rusty_libc::process::geteuid();
    Principal::unix(uid, platform_linux::user_name(uid))
        .map_err(|e| io::Error::other(format!("uid {uid}: {e}")))
}

/// The principal every client of this server has: its own user's SID, the
/// only peer [`peer_check`] lets in.
#[cfg(windows)]
fn owner() -> io::Result<Principal> {
    let sid = platform_windows::sys::security::UserSid::current()
        .and_then(|sid| sid.to_sid_string())
        .map_err(|e| io::Error::other(format!("our own SID: {e:?}")))?;
    Principal::new(format!("sid:{sid}"), "")
        .map_err(|e| io::Error::other(format!("SID {sid}: {e}")))
}

/// Whether a connection's peer may be served.
#[cfg(any(target_os = "linux", windows))]
pub(crate) enum Peer {
    Allowed,
    /// The login front door: the connection starts with a preface naming
    /// the principal it verified.
    #[cfg(target_os = "linux")]
    Forwarded,
    /// A user a shared server lists (C26, D232): served as this principal,
    /// without passing descriptors.
    #[cfg(target_os = "linux")]
    Guest(Principal),
    /// Who was refused, for the log.
    Refused(String),
}

#[cfg(target_os = "linux")]
fn peer_check(stream: &UnixStream) -> io::Result<Peer> {
    owned_by(stream, rusty_libc::process::geteuid())
}

#[cfg(target_os = "linux")]
fn owned_by(stream: &UnixStream, owner: u32) -> io::Result<Peer> {
    let uid = stream.peer_cred()?.uid();
    Ok(if uid == owner {
        Peer::Allowed
    } else {
        Peer::Refused(format!("uid {uid}"))
    })
}

/// The peer's process, then that process's token user, compared with ours.
#[cfg(windows)]
fn peer_check(stream: &UnixStream) -> io::Result<Peer> {
    let pid = stream.peer_pid()?;
    let mine = platform_windows::is_current_user(pid)
        .map_err(|e| io::Error::other(format!("pid {pid}: {e:?}")))?;
    Ok(if mine {
        Peer::Allowed
    } else {
        Peer::Refused(format!("pid {pid}"))
    })
}

#[cfg(any(target_os = "linux", windows))]
async fn serve_for(
    listener: UnixListener,
    config: Config,
    udp: Option<Udp>,
    allowed: impl Fn(&UnixStream) -> io::Result<Peer>,
    idle: Option<Duration>,
    #[cfg(target_os = "linux")] guests: Option<shared::Guests>,
    #[cfg(not(target_os = "linux"))] guests: Option<()>,
    stop: impl Future<Output = ()>,
) -> io::Result<()> {
    let socket = listener
        .local_addr()
        .ok()
        .and_then(|addr| addr.as_pathname().map(std::path::absolute))
        .and_then(Result::ok);
    let owner = owner()?;
    let state = state::State::shared(config, socket);
    state.borrow_mut().serve_as(owner.clone());
    if guests.is_some() {
        state.borrow_mut().share_leases(owner.clone());
    }
    state
        .borrow_mut()
        .load_config()
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    state.borrow_mut().restore(&state);
    rusty_tokio::task::spawn_local(state::watch_processes(std::rc::Rc::downgrade(&state)));
    rusty_tokio::task::spawn_local(state::save_periodically(std::rc::Rc::downgrade(&state)));
    if let Some(after) = state.borrow().park_after() {
        rusty_tokio::task::spawn_local(state::park_periodically(
            std::rc::Rc::downgrade(&state),
            after,
        ));
    }
    let requested = state.borrow_mut().stop_on_request();
    let served = rusty_tokio::select! {
        result = serve_clients(listener, state.clone(), udp, allowed, owner, guests.as_ref().cloned()) => result,
        result = serve_tailnet(guests.as_ref().cloned(), state.clone()) => result,
        result = serve_tls(guests, state.clone()) => result,
        () = stop => Ok(()),
        () = idle_for(&state, idle) => Ok(()),
        () = stop_requested(requested) => Ok(()),
    };
    let hosts = state.borrow_mut().stop();
    if !hosts.shut_down(pty::SHUTDOWN).await {
        eprintln!(
            "rusty-mux-server: a console was still shutting down after {:?}",
            pty::SHUTDOWN
        );
    }
    served
}

/// Serves the tailnet listener of a shared server (C27); never without one.
#[cfg(target_os = "linux")]
async fn serve_tailnet(guests: Option<shared::Guests>, state: state::Shared) -> io::Result<()> {
    let tailnet = guests.as_ref().and_then(shared::Guests::take_tailnet);
    match (tailnet, guests) {
        (Some(tailnet), Some(guests)) => shared::accept_tailnet(tailnet, state, guests).await,
        _ => std::future::pending().await,
    }
}

#[cfg(not(target_os = "linux"))]
async fn serve_tailnet(_guests: Option<()>, _state: state::Shared) -> io::Result<()> {
    std::future::pending().await
}

/// Serves the TLS listener of a shared server (#506); never without one.
#[cfg(target_os = "linux")]
async fn serve_tls(guests: Option<shared::Guests>, state: state::Shared) -> io::Result<()> {
    let tls = guests.as_ref().and_then(shared::Guests::take_tls);
    match (tls, guests) {
        (Some(tls), Some(guests)) => tls::accept_tls(tls, state, guests).await,
        _ => std::future::pending().await,
    }
}

#[cfg(not(target_os = "linux"))]
async fn serve_tls(_guests: Option<()>, _state: state::Shared) -> io::Result<()> {
    std::future::pending().await
}

/// Resolves once a client has asked for a clean stop (C36b), after its
/// connection has had a turn to send the answer. Never if the request
/// can no longer come.
#[cfg(any(target_os = "linux", windows))]
async fn stop_requested(requested: rusty_tokio::sync::oneshot::Receiver<()>) {
    if requested.await.is_err() {
        return std::future::pending().await;
    }
    rusty_tokio::task::yield_now().await;
}

/// How often [`idle_for`] looks.
#[cfg(any(target_os = "linux", windows))]
const IDLE_TICK: Duration = Duration::from_millis(250);

/// Resolves once `state` has been idle for `after` without a break; never
/// without `after`.
#[cfg(any(target_os = "linux", windows))]
async fn idle_for(state: &state::Shared, after: Option<Duration>) {
    let Some(after) = after else {
        return std::future::pending().await;
    };
    let mut since: Option<std::time::Instant> = None;
    loop {
        rusty_tokio::time::sleep(IDLE_TICK).await;
        if !state.borrow().is_idle() {
            since = None;
            continue;
        }
        if since.get_or_insert_with(std::time::Instant::now).elapsed() >= after {
            return;
        }
    }
}

/// Serves clients on `listener`, and on `udp` if given, until either fails.
/// Every peer `allowed` lets in is `owner`.
#[cfg(any(target_os = "linux", windows))]
async fn serve_clients(
    listener: UnixListener,
    state: state::Shared,
    udp: Option<Udp>,
    allowed: impl Fn(&UnixStream) -> io::Result<Peer>,
    owner: Principal,
    #[cfg(target_os = "linux")] guests: Option<shared::Guests>,
    #[cfg(not(target_os = "linux"))] guests: Option<()>,
) -> io::Result<()> {
    let Some(udp) = udp else {
        return accept(listener, state, allowed, owner, guests).await;
    };
    let registry = datagram::Registry::new(udp.socket.local_addr()?.port());
    let lifetimes = state::Lifetimes {
        idle: udp.idle,
        lease: datagram::LEASE_SILENCE,
        life: udp.life,
    };
    state
        .borrow_mut()
        .offer_datagrams(registry.clone(), lifetimes);
    let socket = std::rc::Rc::new(udp.socket);
    rusty_tokio::select! {
        result = accept(listener, state.clone(), allowed, owner, guests) => result,
        result = datagram::serve(socket, registry, state, udp.idle, datagram::LEASE_SILENCE, udp.life) => result,
    }
}

/// Accepts socket clients, each of `owner`: a personal server lets in only
/// its own user.
#[cfg(any(target_os = "linux", windows))]
async fn accept(
    listener: UnixListener,
    state: state::Shared,
    allowed: impl Fn(&UnixStream) -> io::Result<Peer>,
    owner: Principal,
    #[cfg(target_os = "linux")] guests: Option<shared::Guests>,
    #[cfg(not(target_os = "linux"))] _guests: Option<()>,
) -> io::Result<()> {
    loop {
        let (stream, _) = listener.accept().await?;
        match allowed(&stream) {
            Ok(Peer::Allowed) => {
                let (rd, wr) = stream.into_split();
                // Only a peer's own connection passes descriptors (C75).
                #[cfg(target_os = "linux")]
                let rd = passed::Reader::new(rd);
                rusty_tokio::task::spawn_local(conn::run(
                    state.clone(),
                    rd,
                    wr,
                    owner.clone(),
                    Transport::Socket,
                    |_, _| {},
                ));
            }
            #[cfg(target_os = "linux")]
            Ok(Peer::Forwarded) => {
                rusty_tokio::task::spawn_local(forwarded(state.clone(), stream));
            }
            #[cfg(target_os = "linux")]
            Ok(Peer::Guest(principal)) => {
                let (rd, wr) = stream.into_split();
                let seen = guests.clone();
                let who = principal.clone();
                rusty_tokio::task::spawn_local(conn::run(
                    state.clone(),
                    rd,
                    wr,
                    principal,
                    Transport::Socket,
                    move |_, cancel| {
                        if let Some(guests) = seen {
                            guests.add(who, cancel);
                        }
                    },
                ));
            }
            Ok(Peer::Refused(who)) => eprintln!("rusty-mux-server: refusing a client of {who}"),
            Err(err) => eprintln!("rusty-mux-server: reading a client's credentials: {err}"),
        }
    }
}

/// How long the front door has to send its preface.
#[cfg(target_os = "linux")]
const PREFACE: Duration = Duration::from_secs(5);

/// Serves a connection from the front door as the principal its preface
/// names; a missing, bad or late preface closes it.
#[cfg(target_os = "linux")]
async fn forwarded(state: state::Shared, stream: UnixStream) {
    let (mut rd, wr) = stream.into_split();
    let principal = match rusty_tokio::time::timeout(PREFACE, login::forward::read(&mut rd)).await {
        Ok(Ok(principal)) => principal,
        Ok(Err(err)) => return eprintln!("rusty-mux-server: a forwarded client: {err}"),
        Err(_) => return eprintln!("rusty-mux-server: a forwarded client sent no preface"),
    };
    conn::run(state, rd, wr, principal, Transport::Socket, |_, _| {}).await;
}

#[cfg(all(test, any(target_os = "linux", windows)))]
mod tests;

#[cfg(not(any(target_os = "linux", windows)))]
pub async fn serve(_listener: UnixListener, _config: Config) -> io::Result<()> {
    Err(unsupported())
}

#[cfg(not(any(target_os = "linux", windows)))]
pub async fn serve_udp(_listener: UnixListener, _config: Config, _udp: Udp) -> io::Result<()> {
    Err(unsupported())
}

#[cfg(not(any(target_os = "linux", windows)))]
pub async fn serve_until(
    _listener: UnixListener,
    _config: Config,
    _udp: Option<Udp>,
    _stop: impl Future<Output = ()>,
) -> io::Result<()> {
    Err(unsupported())
}

#[cfg(not(any(target_os = "linux", windows)))]
pub async fn serve_until_idle(
    _listener: UnixListener,
    _config: Config,
    _udp: Option<Udp>,
    _idle: Duration,
    _stop: impl Future<Output = ()>,
) -> io::Result<()> {
    Err(unsupported())
}

#[cfg(not(any(target_os = "linux", windows)))]
fn unsupported() -> io::Error {
    io::Error::new(
        io::ErrorKind::Unsupported,
        "rusty_mux_server hosts PTYs on Linux and Windows only",
    )
}

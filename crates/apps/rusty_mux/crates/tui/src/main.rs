//! `rusty-mux [--ssh HOST] [<socket> [block]]`: show a rusty_mux block's
//! window on this terminal, starting with that block focused. Without a
//! socket it uses `$RUSTY_MUX_SOCKET`, else the default socket (C69,
//! `rusty_mux_proto::endpoint`), starting a server there if none answers
//! (`rusty_mux_client::autostart`); `--ssh` needs one. With `--ssh`
//! the socket is the server's absolute path on HOST, reached through one
//! OpenSSH (8.7 or later) forward (`RUSTY_MUX_SSH` names another `ssh`
//! program); the client asks for nothing until the forward is up, so a
//! password prompt works. Windows, whose OpenSSH cannot forward a local
//! Unix socket, runs `rusty-mux-ctl bridge` on HOST over one `ssh` per
//! connection instead (C79), so only its first login may ask: later ones
//! need a key or an agent. `RUSTY_MUX_REMOTE_CTL` names the remote
//! `rusty-mux-ctl`, as shell text, when a non-login shell's `PATH` does
//! not reach it. If the path to HOST is lost (a silent
//! heartbeat or a dropped forward), the client logs in again without
//! prompting, with backoff, and takes its clients over, keeping the
//! screen and the input lease; it stops if the server let them go.
//! Without a block id it creates a session, window and block first.
//! Ctrl-] then `d` detaches; the blocks keep running and the focused one's
//! id is printed for reattaching. The other Ctrl-] commands are listed in
//! `rusty_mux_tui::keys`. The focus is the window's, shared with every
//! other client (`rusty_mux_tui::follow`), and the client shows the
//! session's active window as it changes. With `RUSTY_MUX_KEYLOG` set to a new file's path,
//! every keyboard read is written to it as one line of hex, to see what a
//! terminal really sends. That is everything typed, passwords included:
//! the file is created the owner's alone (mode 0600 on Unix, an
//! owner-only DACL on Windows), and an existing file is refused.
//! Over a slow path, typing at a prompt shows underlined ahead of the
//! server's echo (`rusty_mux_tui::predict`), in a split window for now;
//! `RUSTY_MUX_PREDICT=off` turns that off.

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let (mut ssh, mut udp_host, mut rest) = (None, None, args.as_slice());
    loop {
        match rest {
            [flag, host, tail @ ..] if flag == "--ssh" => {
                (ssh, rest) = (Some(host.as_os_str()), tail)
            }
            [flag, host, tail @ ..] if flag == "--udp-host" => {
                (udp_host, rest) = (Some(host.as_os_str()), tail)
            }
            _ => break,
        }
    }
    let bad = (rest.is_empty() && ssh.is_some()) || rest.len() > 2;
    if bad || (udp_host.is_some() && ssh.is_none()) {
        eprintln!("usage: rusty-mux [--ssh HOST [--udp-host HOST]] [<socket> [block]]");
        return ExitCode::from(2);
    }
    let local;
    if rest.is_empty() {
        match default_socket() {
            Ok(socket) => local = [socket.into_os_string()],
            Err(err) => {
                eprintln!("rusty-mux: {err}");
                return ExitCode::from(2);
            }
        }
        rest = &local;
    }
    match client::run(ssh, udp_host, rest) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("rusty-mux: {err}");
            ExitCode::FAILURE
        }
    }
}

/// The keyboard with the bindings of the config file (C43); a config that
/// does not check is named once and the built-in keys stay.
fn configured_keys() -> rusty_mux_tui::keys::Keys {
    match rusty_mux_client::keymap::Keymap::load(|name| std::env::var_os(name)) {
        Ok(map) => rusty_mux_tui::keys::Keys::with_keymap(map),
        Err(why) => {
            eprintln!("rusty-mux: key bindings not used: {why}");
            rusty_mux_tui::keys::Keys::default()
        }
    }
}

/// The socket when none is named: `$RUSTY_MUX_SOCKET`, else the default,
/// on which a server is started if nothing answers (C69).
fn default_socket() -> Result<std::path::PathBuf, String> {
    use rusty_mux_proto::endpoint::{Origin, resolve};
    let (socket, origin) = resolve(None, |name| std::env::var_os(name))?;
    #[cfg(any(target_os = "linux", windows))]
    if origin == Origin::Default {
        rusty_mux_client::autostart::ensure(&socket)?;
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    let _ = (origin, Origin::Default);
    Ok(socket)
}

#[cfg(not(any(target_os = "linux", windows)))]
mod client {
    pub fn run(
        _ssh: Option<&std::ffi::OsStr>,
        _udp_host: Option<&std::ffi::OsStr>,
        _args: &[std::ffi::OsString],
    ) -> Result<(), String> {
        Err("the client runs on Linux and Windows only".into())
    }
}

#[cfg(any(target_os = "linux", windows))]
mod client {
    use std::collections::HashMap;
    use std::ffi::{OsStr, OsString};
    use std::io::Write;
    use std::net::Shutdown;
    #[cfg(unix)]
    use std::os::unix::net::UnixStream;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::{Receiver as Inbox, RecvTimeoutError, Sender, channel};
    use std::sync::{Arc, Mutex, PoisonError};
    use std::thread::JoinHandle;
    use std::time::{Duration, Instant};

    use platform::term::Terminal;
    #[cfg(target_os = "linux")]
    use platform_linux::LinuxTerminal as Term;
    #[cfg(windows)]
    use platform_windows::{WindowsTerminal as Term, WindowsUnixStream as UnixStream};
    use rusty_mux_client::attach::{
        Back, CONTROL, FLOATING, HANDSHAKE, Missed, Opened, Plan, Requests, Shape, Welcomed,
        backoff, clone, connect, first_session_name, reach, shape_of, take_over,
    };
    use rusty_mux_client::checkpoint::Receiver;
    use rusty_mux_client::clipboard::osc52_set;
    use rusty_mux_core::{
        Axis, BlockId, Event, Float, FloatRect, Layout, Rect, SessionId, Share, Side, Size, Toward,
        WindowId,
    };
    use rusty_mux_proto::schema::Value;
    use rusty_mux_proto::{AgentMeta, Entry, Features, Launch, Message, Takeover};
    use rusty_mux_tui::actions;
    use rusty_mux_tui::explorer::{self, Call, Explorer, Step as Explored};
    use rusty_mux_tui::find::{Find, Step};
    use rusty_mux_tui::floats;
    use rusty_mux_tui::follow::Follow;
    use rusty_mux_tui::keys::{Action, Dir, Keys};
    use rusty_mux_tui::pair::{self, Pair, Settings, Step as PairStep};
    use rusty_mux_tui::predict::{Gate, Overlay, Predictor};
    use rusty_mux_tui::screen::{self, Frame, Passed, View};
    use rusty_mux_tui::{Conn, NoWin32Input, RESTORE, create_private, modes, pass};
    use rusty_term_core::{AnsiParser, Grid};
    use rusty_uuid::Uuid;

    /// How often the loop wakes with nothing to do, to notice the local
    /// terminal changing size.
    const TICK: Duration = Duration::from_millis(100);

    /// What a block's connection needs for predictive echo: acks to check
    /// guesses by and round trips to time the path with.
    const PREDICT: Features = Features::ECHO_ACK.union(Features::SYNC);

    /// How often a client that can reconnect asks the server for a sign of
    /// life, and how long without one counts as a lost path.
    const BEAT: Duration = Duration::from_secs(5);
    const DEAD: Duration = Duration::from_secs(15);

    /// How long a path that can tell (UDP, whose server sends a keepalive
    /// after 3 s of silence) may go without a datagram before it is lost.
    const SILENT: Duration = Duration::from_secs(6);
    /// At most this many typed actions wait for a move onto UDP to end.
    const HELD: usize = 1024;
    /// How many points of its split Ctrl-] H, J, K or L moves a block's
    /// edge.
    const STEP: u8 = 5;
    /// At most this many bytes typed wait for a block's lease.
    const WAITING: usize = 64 * 1024;

    /// How long a layout change that drops shown blocks waits for their own
    /// close, so their last output shows first.
    const GRACE: Duration = Duration::from_millis(500);

    /// Never set: for waits nothing cancels.
    static NEVER: AtomicBool = AtomicBool::new(false);

    /// A block's connection: the block, and which of the connections the
    /// client opened for it, so a stale one's messages are told apart.
    type Tag = (BlockId, u64);

    /// Something for the main loop.
    enum Input {
        Keys(Vec<u8>),
        /// A message on the control connection opened `n`th.
        Control(u64, Message),
        /// The control connection opened `n`th ended.
        ControlEnded(u64),
        Pane(Tag, Message),
        PaneEnded(Tag),
        /// The path to the server came back, its clients taken over, or
        /// did not.
        Rejoined(Result<Back, Missed>),
        /// The clients moved back onto UDP after a fallback to SSH, or
        /// did not.
        Moved(Result<Back, Missed>),
    }

    /// Brings back a lost path to the server, make before break: a fresh
    /// path comes up beside the old one, which may still hold the server's
    /// connections, and so its clients, open until they are taken over.
    trait Rejoin: Send {
        /// Brings up a fresh path beside the one in use, giving up once
        /// `cancel` is set; returns the socket to connect to. With `keep`,
        /// an SSH forward in use that is still running is tried first.
        fn fresh(&mut self, keep: bool, cancel: &AtomicBool) -> Result<PathBuf, String>;
        /// The clients are taken over on the fresh path: the [`Pulses`] read
        /// from now on are those it will settle to, set before the main
        /// loop hears of it, so the old path's silence cannot count against
        /// the fresh one.
        fn listen(&mut self);
        /// The clients are taken over: the fresh path is the one in use,
        /// and the old one stops.
        fn settle(&mut self);
        /// The fresh path failed: it stops, and the old one stays.
        fn discard(&mut self);
        /// Brings up association `id` under `key` on the server's UDP
        /// `port` as a fresh path, once it answers a probe; returns the
        /// socket to connect to.
        fn datagram(&mut self, port: u16, id: [u8; 8], key: [u8; 32]) -> Result<PathBuf, String>;
        /// Makes the UDP path kept since a fallback to SSH the fresh path,
        /// once it answers a probe; returns the socket to connect to.
        fn standby(&mut self) -> Result<PathBuf, String>;
        /// When the path in use, and the UDP path kept since a fallback,
        /// last heard the server, kept current as paths change.
        fn pulses(&self) -> Pulses;
    }

    /// The [`Pulse`]s of the path in use and of the one kept in standby.
    #[derive(Clone, Default)]
    struct Pulses {
        current: Pulse,
        standby: Pulse,
    }

    /// When the path in use last heard the server, for a path that can
    /// tell; shared between the path, which sets it, and the main loop.
    #[derive(Clone, Default)]
    struct Pulse(Arc<Mutex<Option<Heard>>>);

    type Heard = Arc<dyn Fn() -> Option<Instant> + Send + Sync>;

    impl Pulse {
        #[cfg(unix)]
        fn set(&self, heard: Option<Heard>) {
            *self.0.lock().unwrap_or_else(PoisonError::into_inner) = heard;
        }

        fn last(&self) -> Option<Instant> {
            let heard = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            heard.as_ref().and_then(|heard| heard())
        }
    }

    /// What the main loop asks of a [`Rejoiner`].
    enum Ask {
        /// Bring up a fresh path and take these clients over on it; with
        /// `true`, try the SSH forward in use first.
        Fresh(Plan, bool),
        /// Move these clients onto a UDP path.
        Move(Onto, Plan),
        Settle,
    }

    /// The UDP path a move goes onto.
    enum Onto {
        /// The one kept in standby since a fallback to SSH.
        Standby,
        /// A new association the server offered: its port, id and key.
        Offer(u16, [u8; 8], [u8; 32]),
    }

    /// Runs a [`Rejoin`] on its own thread, so the keys, the heartbeat and
    /// detaching stay live while it logs in and takes the clients over;
    /// each attempt comes back as [`Input::Rejoined`]. Dropping it cancels
    /// the attempt under way, waits for it to give up, then drops the
    /// [`Rejoin`].
    struct Rejoiner {
        ask: Option<Sender<Ask>>,
        cancel: Arc<AtomicBool>,
        thread: Option<JoinHandle<()>>,
    }

    impl Rejoiner {
        fn spawn(mut rejoin: Box<dyn Rejoin>, tx: Sender<Input>) -> Self {
            let (ask, asked) = channel();
            let cancel = Arc::new(AtomicBool::new(false));
            let cancelled = cancel.clone();
            let thread = std::thread::spawn(move || {
                while let Ok(ask) = asked.recv() {
                    let (path, plan, tell): (_, _, fn(_) -> _) = match ask {
                        Ask::Fresh(plan, keep) => {
                            (rejoin.fresh(keep, &cancelled), plan, Input::Rejoined)
                        }
                        Ask::Move(onto, plan) => {
                            let path = match onto {
                                Onto::Standby => rejoin.standby(),
                                Onto::Offer(port, id, key) => rejoin.datagram(port, id, key),
                            };
                            (path, plan, Input::Moved)
                        }
                        Ask::Settle => {
                            rejoin.settle();
                            continue;
                        }
                    };
                    let back = bring_back(rejoin.as_mut(), path, |socket| {
                        take_over(socket, plan, &cancelled)
                    });
                    if tx.send(tell(back)).is_err() {
                        return;
                    }
                }
            });
            Self {
                ask: Some(ask),
                cancel,
                thread: Some(thread),
            }
        }

        fn ask(&self, ask: Ask) {
            if let Some(sender) = &self.ask {
                // The thread only stops when this is dropped.
                let _ = sender.send(ask);
            }
        }
    }

    /// Takes the clients over by `take` on `path`, a fresh path or the one
    /// in standby. On success the path is listened to before the attempt
    /// returns, so before the main loop can read the [`Pulses`] again; on
    /// failure it is discarded.
    fn bring_back<T>(
        rejoin: &mut dyn Rejoin,
        path: Result<PathBuf, String>,
        take: impl FnOnce(PathBuf) -> Result<T, Missed>,
    ) -> Result<T, Missed> {
        let back = path.map_err(Missed::Retry).and_then(take);
        match &back {
            Ok(_) => rejoin.listen(),
            Err(_) => rejoin.discard(),
        }
        back
    }

    impl Drop for Rejoiner {
        fn drop(&mut self) {
            self.cancel.store(true, Ordering::Release);
            drop(self.ask.take());
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
    }

    /// The connections of a lost path, kept open until their clients are
    /// taken over: hanging up could reach the server first, and end them.
    /// The control connection's stream stays the app's until then; its
    /// reader is joined once that stream is shut, and each block's
    /// connection is hung up as it drops.
    struct Abandoned {
        reader: Option<JoinHandle<()>>,
        panes: Vec<Pane>,
    }

    impl Drop for Abandoned {
        fn drop(&mut self) {
            self.panes.clear();
            self.reader.take().into_iter().for_each(join_within);
        }
    }

    /// The path to the server is down.
    struct Lost {
        /// Failed attempts to bring it back, and why the last one failed.
        tries: u32,
        why: Option<String>,
        /// When to try again; `None` while an attempt is under way.
        retry: Option<Instant>,
        /// The SSH forward in use is likely sound: a move onto UDP broke
        /// after it took over the control client. Tried once, before a
        /// new login.
        keep: bool,
    }

    /// Getting onto UDP from SSH (UDP-TRANSPORT.md): back onto the path
    /// given up for SSH once it is heard again, or, for a client that never
    /// reached UDP, onto a new association the server offers.
    struct Standby {
        /// When the path given up last heard the server.
        pulse: Pulse,
        /// Whether to ask the server for a new association: the client
        /// stayed on SSH from the start.
        asks: bool,
        moving: Moving,
        /// Failed moves since the last one that worked.
        tries: u32,
        /// No move before this.
        next: Instant,
    }

    /// Where a move onto UDP stands.
    enum Moving {
        Idle,
        /// The server was asked for a new association by this request.
        Asked(u64),
        /// The clients are being taken over on UDP.
        Taking(Taking),
    }

    /// While the clients are taken over, the old path's connections end
    /// one by one: no loss if the move goes through, but a real one if it
    /// fails before any client moved. What is typed meanwhile, keys and
    /// focus alike, waits for the path it will go on, in order.
    #[derive(Default)]
    struct Taking {
        /// An old connection ended, or a request on one failed.
        ended: bool,
        held: Vec<Aimed>,
        /// Until every block's old connection has written what was sent on
        /// it, the clients are not asked to move.
        drain: Option<Drain>,
    }

    /// Before the clients are taken over, each block's old connection is
    /// asked for a `Sync`. The server answers it only once every input sent
    /// before it is written to the block, so the takeover, which ends the
    /// old connection's reads, cannot drop keys still on their way.
    struct Drain {
        onto: Onto,
        /// The `Sync`s not answered yet, by block.
        syncs: Vec<(BlockId, u64)>,
        /// Given up after this: the move waits for a later try.
        by: Instant,
    }

    /// An action held for later, with the block it was typed for: the one
    /// in focus then, or for a focus change, the one it moved to. Taken
    /// later only on that block, never on another the focus has since
    /// gone to, by this client's keys or by another client's layout.
    #[derive(Debug, PartialEq)]
    struct Aimed {
        at: BlockId,
        action: Action,
    }

    /// Whether `held` holds a detach.
    fn detaching(held: &[Aimed]) -> bool {
        held.iter().any(|aimed| aimed.action == Action::Detach)
    }

    /// What became of an action typed while a move may be under way.
    #[derive(Debug, PartialEq)]
    enum Held {
        /// No move: act on it now.
        Now(Action),
        Kept,
        /// [`HELD`] actions are waiting already: dropped.
        Full,
    }

    /// What to do once a move onto UDP is over.
    #[derive(Debug, PartialEq)]
    enum After<T> {
        /// Every client moved: take `T`, the path brought up.
        Install(T),
        /// Nothing moved, and nothing was lost meanwhile: stay on SSH.
        Stay,
        /// Lose the path, taking the clients over with this control
        /// takeover if the move left a newer one.
        Lose(Option<Takeover>),
        /// The server let a client go.
        End,
    }

    impl Standby {
        /// An action typed: held during a move, else given back to act on
        /// now. A detach is held too, past the bound, so the clients the
        /// move takes over are detached on the path they end up on, not
        /// left to the server as orphans; a move is over within its
        /// probe and [`HANDSHAKE`]. Nothing typed after it is kept: it was
        /// meant for whatever the terminal shows once the client stops.
        fn hold(&mut self, aimed: Aimed) -> Held {
            match &mut self.moving {
                Moving::Taking(taking) if detaching(&taking.held) => Held::Full,
                Moving::Taking(taking)
                    if taking.held.len() >= HELD && aimed.action != Action::Detach =>
                {
                    Held::Full
                }
                Moving::Taking(taking) => {
                    taking.held.push(aimed);
                    Held::Kept
                }
                Moving::Idle | Moving::Asked(_) => Held::Now(aimed.action),
            }
        }

        /// Gives up a move still draining, which no client has moved for:
        /// the actions it held, to take on the path in use.
        fn undrain(&mut self) -> Option<Vec<Aimed>> {
            let Moving::Taking(Taking { drain: Some(_), .. }) = &self.moving else {
                return None;
            };
            match std::mem::replace(&mut self.moving, Moving::Idle) {
                Moving::Taking(taking) => Some(taking.held),
                Moving::Idle | Moving::Asked(_) => None,
            }
        }

        /// A block's `Sync` was answered, if `answered`: the move to ask
        /// for once every block's was.
        fn synced(&mut self, answered: Option<(BlockId, u64)>) -> Option<Onto> {
            let Moving::Taking(Taking { drain, .. }) = &mut self.moving else {
                return None;
            };
            let syncs = &mut drain.as_mut()?.syncs;
            syncs.retain(|sync| Some(*sync) != answered);
            match syncs.is_empty() {
                true => drain.take().map(|drain| drain.onto),
                false => None,
            }
        }

        /// Whether a move still draining is past its time at `now`.
        fn late(&self, now: Instant) -> bool {
            matches!(&self.moving, Moving::Taking(Taking { drain: Some(drain), .. }) if now >= drain.by)
        }

        /// The actions held by a move under way.
        fn held(&self) -> &[Aimed] {
            match &self.moving {
                Moving::Taking(taking) => &taking.held,
                Moving::Idle | Moving::Asked(_) => &[],
            }
        }

        /// A connection ended or failed: whether to lose the path now.
        /// During a move it is left to the move: see [`Standby::finish`].
        fn lose(&mut self) -> bool {
            match &mut self.moving {
                Moving::Taking(taking) => {
                    taking.ended = true;
                    false
                }
                // An answer to it would come on the connection given up.
                Moving::Asked(_) => {
                    self.moving = Moving::Idle;
                    true
                }
                Moving::Idle => true,
            }
        }

        /// No move before a while from `now`, longer after each failed one,
        /// as [`backoff`] says.
        fn wait(&mut self, now: Instant) {
            self.tries += 1;
            let wait = backoff(self.tries);
            self.next = now + wait;
        }

        /// A move is over, at `now`: what to do, and the actions held during
        /// it, in order, to take on whatever path the client is left on.
        /// Connections that ended during a move that went through were its
        /// own takeovers; during one that failed before any client moved,
        /// they ended for real.
        fn finish<T>(&mut self, moved: Result<T, Missed>, now: Instant) -> (After<T>, Vec<Aimed>) {
            let taking = match std::mem::replace(&mut self.moving, Moving::Idle) {
                Moving::Taking(taking) => taking,
                Moving::Idle | Moving::Asked(_) => Taking::default(),
            };
            let after = match moved {
                Ok(back) => {
                    // On UDP: a later fallback keeps its path in standby.
                    (self.tries, self.asks) = (0, false);
                    After::Install(back)
                }
                Err(Missed::Retry(_)) => {
                    self.wait(now);
                    match taking.ended {
                        true => After::Lose(None),
                        false => After::Stay,
                    }
                }
                Err(Missed::Broken(_, me)) => After::Lose(Some(me)),
                Err(Missed::Dropped) => After::End,
            };
            (after, taking.held)
        }
    }

    /// When the client last asked for and had a sign of life.
    struct Beat {
        asked: Instant,
        heard: Instant,
    }

    /// Why the client stopped.
    enum Ended {
        Detached,
        /// The window's last block closed, or the window did.
        Closed,
        /// The server went away.
        Disconnected,
        /// The path came back, but the server had let this client go.
        Dropped,
        /// The local terminal stopped taking output.
        Stdout,
        Failed(String),
    }

    /// How long the client waits for an SSH forward to come up, the login
    /// included: a first login may wait on a password, a later one may not.
    const LOGIN: Duration = Duration::from_secs(120);
    const RELOGIN: Duration = Duration::from_secs(10);

    /// Attaches to the server at `args[0]`, through a forward to `ssh`'s
    /// host when given, which stops when the client does. A server that
    /// offers UDP is reached on `udp_host`, or on the host `ssh` resolves.
    pub fn run(
        ssh: Option<&OsStr>,
        udp_host: Option<&OsStr>,
        args: &[OsString],
    ) -> Result<(), String> {
        match ssh {
            Some(host) => remote(host, udp_host, Path::new(&args[0]), args.get(1)),
            None => attach(PathBuf::from(&args[0]), args.get(1), None),
        }
    }

    /// Attaches through a forward to `socket` on `host`, stopped on return.
    /// A lost path is brought back with a fresh forward ([`SshPath`]) that
    /// may not ask for anything, since the client is reading the terminal.
    #[cfg(unix)]
    fn remote(
        host: &OsStr,
        udp_host: Option<&OsStr>,
        socket: &Path,
        block: Option<&OsString>,
    ) -> Result<(), String> {
        use rusty_mux_client::ssh::{Forward, Login};

        let host = host
            .to_str()
            .ok_or("--ssh: the host is not UTF-8")?
            .to_owned();
        let udp_host = udp_host
            .map(|h| h.to_str().ok_or("--udp-host: the host is not UTF-8"))
            .transpose()?
            .map(str::to_owned);
        let remote = socket.to_owned();
        let program = std::env::var_os("RUSTY_MUX_SSH").unwrap_or_else(|| "ssh".into());
        let mut first = Forward::start(&program, &host, &remote, Login::Interactive)?;
        first.wait_ready(LOGIN, || false)?;
        let local = first.socket().to_owned();
        let path = SshPath {
            program,
            host,
            udp_host,
            remote,
            current: Route::Ssh(first),
            fresh: None,
            standby: None,
            onto_standby: false,
            pulses: Pulses::default(),
        };
        attach(local, block, Some(Box::new(path)))
    }

    /// How long the server has to answer a UDP probe before the client
    /// stays on, or goes back to, SSH.
    #[cfg(unix)]
    const PROBE: Duration = Duration::from_secs(2);

    /// One way to the server: an SSH forward, or a UDP association.
    #[cfg(unix)]
    enum Route {
        /// Dropping it stops the forward.
        Ssh(rusty_mux_client::ssh::Forward),
        Udp(rusty_mux_tui::udp::Relay),
    }

    /// The routes to the server: the one in use, a fresh one until the
    /// clients are taken over on it, and the association given up for SSH,
    /// kept to move back to once it is heard again.
    #[cfg(unix)]
    struct SshPath {
        program: OsString,
        host: String,
        /// Where to send UDP, if not to the host `ssh` resolves.
        udp_host: Option<String>,
        remote: PathBuf,
        current: Route,
        fresh: Option<Route>,
        standby: Option<rusty_mux_tui::udp::Relay>,
        /// The fresh path is the one in standby.
        onto_standby: bool,
        pulses: Pulses,
    }

    #[cfg(unix)]
    impl Rejoin for SshPath {
        /// The association in use, if it answers a probe; with `keep`, the
        /// SSH forward in use, if still running; otherwise a new SSH
        /// forward.
        fn fresh(&mut self, keep: bool, cancel: &AtomicBool) -> Result<PathBuf, String> {
            use rusty_mux_client::ssh::{Forward, Login};

            self.discard();
            match &mut self.current {
                Route::Udp(relay) if relay.probe(PROBE) => return Ok(relay.socket().to_owned()),
                Route::Ssh(forward) if keep => {
                    if forward.running() {
                        return Ok(forward.socket().to_owned());
                    }
                }
                _ => {}
            }
            let mut next = Forward::start(&self.program, &self.host, &self.remote, Login::Batch)?;
            next.wait_ready(RELOGIN, || cancel.load(Ordering::Acquire))?;
            let local = next.socket().to_owned();
            self.fresh = Some(Route::Ssh(next));
            Ok(local)
        }

        fn listen(&mut self) {
            use rusty_mux_tui::udp::Relay;

            // The paths in use and in standby once settled; see `settle`.
            let (current, standby): (Option<&Relay>, Option<&Relay>) =
                match (self.onto_standby, &self.fresh, &self.current) {
                    (true, _, _) => (self.standby.as_ref(), None),
                    (false, None, _) => return,
                    (false, Some(Route::Udp(relay)), _) => (Some(relay), None),
                    (false, Some(Route::Ssh(_)), Route::Udp(relay)) => (None, Some(relay)),
                    (false, Some(Route::Ssh(_)), Route::Ssh(_)) => (None, self.standby.as_ref()),
                };
            self.pulses.current.set(current.map(heard));
            self.pulses.standby.set(standby.map(heard));
        }

        fn settle(&mut self) {
            self.listen();
            if std::mem::take(&mut self.onto_standby) {
                self.fresh = self.standby.take().map(Route::Udp);
            }
            let Some(fresh) = self.fresh.take() else {
                return;
            };
            // Stops the old forward, or the old association unless it is
            // given up for SSH: that one is kept to move back to.
            match (std::mem::replace(&mut self.current, fresh), &self.current) {
                (Route::Udp(relay), Route::Ssh(_)) => self.standby = Some(relay),
                (_, Route::Udp(_)) => self.standby = None,
                _ => {}
            }
        }

        fn standby(&mut self) -> Result<PathBuf, String> {
            self.discard();
            let relay = self.standby.as_ref().ok_or("no UDP path in standby")?;
            if !relay.probe(PROBE) {
                return Err("the UDP path did not answer".into());
            }
            self.onto_standby = true;
            Ok(relay.socket().to_owned())
        }

        fn pulses(&self) -> Pulses {
            self.pulses.clone()
        }

        fn discard(&mut self) {
            self.fresh = None;
            self.onto_standby = false;
        }

        fn datagram(&mut self, port: u16, id: [u8; 8], key: [u8; 32]) -> Result<PathBuf, String> {
            use std::net::ToSocketAddrs;

            self.fresh = None;
            let host = match &self.udp_host {
                Some(host) => host.clone(),
                None => rusty_mux_client::ssh::hostname(&self.program, &self.host)?,
            };
            let mut servers: Vec<_> = (host.as_str(), port)
                .to_socket_addrs()
                .map_err(|e| format!("resolving {host}: {e}"))?
                .collect();
            servers.dedup();
            let relay = rusty_mux_tui::udp::reach(&servers, id, &key, PROBE)?;
            let local = relay.socket().to_owned();
            self.fresh = Some(Route::Udp(relay));
            Ok(local)
        }
    }

    /// When `relay` last heard the server, for a [`Pulse`].
    #[cfg(unix)]
    fn heard(relay: &rusty_mux_tui::udp::Relay) -> Heard {
        let heard = relay.heard();
        Arc::new(move || heard.last())
    }

    /// Attaches through a [`Bridge`](rusty_mux_client::ssh::Bridge) to
    /// `socket` on `host`, Windows' way to the server, since its OpenSSH
    /// cannot forward a local Unix socket (C79). The remote
    /// `rusty-mux-ctl` is `RUSTY_MUX_REMOTE_CTL`, as shell text, when set.
    /// UDP is Unix only, so `udp_host` is refused.
    #[cfg(windows)]
    fn remote(
        host: &OsStr,
        udp_host: Option<&OsStr>,
        socket: &Path,
        block: Option<&OsString>,
    ) -> Result<(), String> {
        use rusty_mux_client::ssh::{Bridge, Login, bridge::CTL};

        if udp_host.is_some() {
            return Err("--udp-host: UDP is supported on Unix only".into());
        }
        let host = host
            .to_str()
            .ok_or("--ssh: the host is not UTF-8")?
            .to_owned();
        let ctl = match std::env::var_os("RUSTY_MUX_REMOTE_CTL") {
            Some(ctl) => ctl
                .into_string()
                .map_err(|_| "RUSTY_MUX_REMOTE_CTL is not UTF-8")?,
            None => CTL.to_owned(),
        };
        let remote = socket.to_owned();
        let program = std::env::var_os("RUSTY_MUX_SSH").unwrap_or_else(|| "ssh".into());
        let mut first = Bridge::start(&program, &host, &ctl, &remote, Login::Interactive)?;
        first.wait_ready(LOGIN, || false)?;
        let local = first.socket().to_owned();
        let path = BridgePath {
            program,
            host,
            ctl,
            remote,
            current: first,
            fresh: None,
        };
        attach(local, block, Some(Box::new(path)))
    }

    /// The bridges to the server: the one in use, and a fresh one until the
    /// clients are taken over on it.
    #[cfg(windows)]
    struct BridgePath {
        program: OsString,
        host: String,
        ctl: String,
        remote: PathBuf,
        current: rusty_mux_client::ssh::Bridge,
        fresh: Option<rusty_mux_client::ssh::Bridge>,
    }

    #[cfg(windows)]
    impl Rejoin for BridgePath {
        /// With `keep`, the bridge in use, if still taking connections;
        /// otherwise a new one, whose first login must not ask.
        fn fresh(&mut self, keep: bool, cancel: &AtomicBool) -> Result<PathBuf, String> {
            use rusty_mux_client::ssh::{Bridge, Login};

            self.discard();
            if keep && self.current.running() {
                return Ok(self.current.socket().to_owned());
            }
            let mut next = Bridge::start(
                &self.program,
                &self.host,
                &self.ctl,
                &self.remote,
                Login::Batch,
            )?;
            next.wait_ready(RELOGIN, || cancel.load(Ordering::Acquire))?;
            let local = next.socket().to_owned();
            self.fresh = Some(next);
            Ok(local)
        }

        /// No bridge can tell when it last heard the server.
        fn listen(&mut self) {}

        fn settle(&mut self) {
            if let Some(fresh) = self.fresh.take() {
                self.current = fresh;
            }
        }

        fn discard(&mut self) {
            self.fresh = None;
        }

        fn datagram(&mut self, _: u16, _: [u8; 8], _: [u8; 32]) -> Result<PathBuf, String> {
            Err("UDP is supported on Unix only".into())
        }

        fn standby(&mut self) -> Result<PathBuf, String> {
            Err("no UDP path in standby".into())
        }

        fn pulses(&self) -> Pulses {
            Pulses::default()
        }
    }

    /// Shows `block` (or a new one) from the server at `socket` until the
    /// client stops; `rejoin`, if given, brings back a lost path.
    fn attach(
        socket: PathBuf,
        block: Option<&OsString>,
        mut rejoin: Option<Box<dyn Rejoin>>,
    ) -> Result<(), String> {
        let stream = connect(&socket)?;
        let mut conn = Conn::new(clone(&stream)?);
        let mut term = Term::new();
        let classic = Size::new(80, 24).map_err(|e| e.to_string())?;
        let area = window_size(&term, classic);
        conn.send(&Message::Hello {
            lazy_images: false,
            version: Some(rusty_mux_proto::VERSION.into()),
            features: FLOATING,
            resume: None,
            takeover: None,
        })
        .map_err(|e| e.to_string())?;
        let mut req = Requests {
            conn: &mut conn,
            next: 1,
            by: None,
            cancel: &NEVER,
        };
        let Welcomed {
            features,
            takeover,
            version,
            ..
        } = req.welcome()?;
        // Said once the screen is restored, where it can be read (C36).
        let older = rusty_mux_client::older::Older::check(CONTROL, features, version.as_deref());
        let block = match block {
            Some(id) => BlockId::from_uuid(parse_uuid(id)?),
            None => req.create(area, first_session_name(features))?,
        };
        let (window, shape) = match features.contains(Features::INSPECT) {
            true => req.place(block)?,
            false => (
                None,
                Shape {
                    layout: Some(Layout::Block(block)),
                    ..Shape::default()
                },
            ),
        };
        let mut next = req.next;
        let (mut socket, mut stream, mut conn, mut takeover) = (socket, stream, conn, takeover);
        // On SSH though UDP was offered and wanted, whether it never
        // answered or the move onto it failed: asked again later.
        let mut stayed = false;
        if let (Some(rejoin), Some(me)) = (rejoin.as_mut(), takeover)
            && features.contains(Features::DATAGRAM)
            && udp_wanted()
        {
            let back = match upgrade(rejoin.as_mut(), &socket, &mut conn, me, next)? {
                Upgraded::Udp(back) => Some(back),
                Upgraded::Ssh(back) => {
                    stayed = true;
                    Some(back)
                }
                Upgraded::Stayed => {
                    stayed = true;
                    None
                }
            };
            if let Some(back) = back {
                (socket, stream, conn) = (back.socket, back.stream, back.conn);
                (takeover, next) = (Some(back.me), back.next);
            }
        }

        let (tx, inbox) = channel();
        let control = Conn::new(clone(&stream)?);
        let reader = {
            let tx = tx.clone();
            std::thread::spawn(move || {
                read(conn, &tx, |m| Input::Control(0, m), Input::ControlEnded(0))
            })
        };
        let keylog = keylog()?;
        let predicting = predicting()?;
        term.enter_raw().map_err(|e| format!("raw mode: {e:?}"))?;
        let stop = Arc::new(AtomicBool::new(false));
        let keyboard = keyboard(tx.clone(), stop.clone(), keylog);
        // Without a sign of life to ask for, or a client to take over, a
        // lost path cannot be told or brought back.
        let rejoins = features.contains(Features::SYNC) && takeover.is_some();
        let pulses = rejoin.as_ref().map(|r| r.pulses()).unwrap_or_default();
        // Kept to the end either way: it owns the forward in use.
        let (rejoiner, kept) = match rejoin {
            Some(rejoin) if rejoins => (Some(Rejoiner::spawn(rejoin, tx.clone())), None),
            other => (None, other),
        };
        let now = Instant::now();
        let mut app = App {
            socket,
            beat: rejoiner.as_ref().map(|_| Beat {
                asked: now,
                heard: now,
            }),
            rejoiner,
            pulse: pulses.current,
            standby: Standby {
                pulse: pulses.standby,
                asks: stayed,
                moving: Moving::Idle,
                tries: 0,
                next: now,
            },
            held: Vec::new(),
            kept: None,
            me: takeover,
            lost: None,
            abandoned: None,
            resumes: HashMap::new(),
            tx,
            control_stream: stream,
            control,
            reader: Some(reader),
            joined: 0,
            predicting,
            next,
            inspect: features.contains(Features::INSPECT),
            layouts: features.contains(Features::LAYOUT),
            editing: features.contains(Features::LAYOUT_EDIT),
            floating: features.contains(Features::FLOATS),
            focusing: features.contains(Features::FOCUS),
            acting: features.contains(Features::CLIENT_ACTIONS),
            follow: Follow::default(),
            session: shape.session,
            listing: None,
            wanted: Wants::default(),
            gone: false,
            window,
            layout: shape.layout,
            zoomed: shape.zoomed,
            floats: shape.floats,
            focus: block,
            panes: HashMap::new(),
            keys: crate::configured_keys(),
            area,
            shown: Shown::Nothing,
            browsing: false,
            finding: None,
            exploring: None,
            pairing: None,
            pair_env: |name| std::env::var(name).ok(),
            split: None,
            arriving: None,
            cards: shape.cards.into_iter().collect(),
            agents: shape.agents.into_iter().collect(),
            rerun_line: None,
            opened: 0,
            mirrored: None,
            passed: None,
            coloured: false,
            #[cfg(test)]
            handed: Vec::new(),
            no_win32: NoWin32Input::default(),
            pending: None,
            detaching: None,
            ended: None,
        };
        // Attached to `block`: it takes the window's shared focus.
        if shape.focused != Some(block) {
            app.focus_on(block);
        }
        app.tell_actions();
        app.sync();
        let ended = app.serve(&term, &inbox);
        let focus = app.focus;
        let down = app.lost.as_ref().map(|lost| lost.why.clone());
        // Stop every reader before touching the terminal, so nothing a
        // block prints lands after the restore. Shutting a socket ends
        // its read; an error only means the server already closed it.
        stop.store(true, Ordering::Release);
        let _ = EXIT_BY.set(Instant::now() + EXIT_JOIN);
        // Detached, a server drops each block's client at once; one whose
        // connection just ends is kept a while for a reconnect, lease and
        // all. Shutting the socket below still delivers this first.
        if app.lost.is_none() {
            for pane in app.panes.values_mut() {
                pane.send(|req| Message::Detach { req });
            }
        }
        let _ = app.control_stream.shutdown(Shutdown::Both);
        app.panes.values().for_each(Pane::hang_up);
        let reader = app.reader.take();
        // Also stops the forward, once any login under way gives up.
        drop(app);
        drop(kept);
        reader.into_iter().for_each(join_within);
        let _ = keyboard.join();
        restore(&mut term);
        if let Some(older) = &older {
            eprintln!("\r\nrusty-mux: {}", older.line("the server"));
        }
        match down {
            Some(Some(why)) => eprintln!("\r\nrusty-mux: the path to the server was down: {why}"),
            Some(None) => eprintln!("\r\nrusty-mux: the path to the server was down"),
            None => {}
        }
        match ended {
            Ended::Closed => println!("\r\nrusty-mux: block {focus} closed"),
            Ended::Detached => println!("\r\nrusty-mux: detached from block {focus}"),
            Ended::Disconnected => {
                println!("\r\nrusty-mux: lost the server; block {focus} may still be running")
            }
            Ended::Dropped => println!(
                "\r\nrusty-mux: the server let this client go while the path was down; \
                 block {focus} may still be running"
            ),
            Ended::Stdout => eprintln!("rusty-mux: the terminal stopped taking output"),
            Ended::Failed(why) => return Err(why),
        }
        Ok(())
    }

    /// Whether the workspace tree may ask which block changed what (D381).
    /// On unless `RUSTY_MUX_ATTRIBUTION=off`: Nano's go lifted the Q111 gate
    /// once the builder-layout check passed (#2017).
    fn attribution_on() -> bool {
        rusty_mux_client::workspace::attribution_from(
            std::env::var_os("RUSTY_MUX_ATTRIBUTION").as_deref(),
        )
    }

    /// Whether to try UDP: unless `RUSTY_MUX_UDP=off`.
    /// Windows never: its path to a remote server is a bridge, with no UDP.
    fn udp_wanted() -> bool {
        cfg!(unix) && std::env::var_os("RUSTY_MUX_UDP").is_none_or(|v| v != "off")
    }

    /// Where [`upgrade`] left the control connection.
    enum Upgraded {
        /// Moved onto UDP.
        Udp(Back),
        /// Taken back over SSH after a failed move onto UDP.
        Ssh(Back),
        /// Still on the connection it had: nothing moved.
        Stayed,
    }

    /// Moves the control connection, the only one so far, from the SSH
    /// forward at `ssh` onto a UDP association, once the association
    /// answers a probe; the forward then stops (UDP-TRANSPORT.md). Until
    /// then nothing has moved, and a failure keeps the client on SSH, said
    /// once. If the move itself fails, its Hello may have taken the client
    /// over already, so the client takes it back over SSH. `Err` only when
    /// that fails too.
    fn upgrade(
        rejoin: &mut dyn Rejoin,
        ssh: &Path,
        conn: &mut Conn<UnixStream>,
        me: Takeover,
        next: u64,
    ) -> Result<Upgraded, String> {
        let mut req = Requests {
            conn,
            next,
            by: Some(Instant::now() + HANDSHAKE),
            cancel: &NEVER,
        };
        let offered = req.open_datagram();
        let next = req.next;
        let plan = || Plan {
            me,
            next,
            window: None,
            resumes: Vec::new(),
        };
        let socket = match offered.and_then(|(port, id, key)| rejoin.datagram(port, id, key)) {
            Ok(socket) => socket,
            Err(why) => {
                rejoin.discard();
                eprintln!("rusty-mux: staying on SSH: {why}");
                return Ok(Upgraded::Stayed);
            }
        };
        let missed = match take_over(socket, plan(), &NEVER) {
            Ok(back) => {
                rejoin.settle();
                return Ok(Upgraded::Udp(back));
            }
            Err(missed) => missed,
        };
        rejoin.discard();
        let why = match missed {
            Missed::Retry(why) | Missed::Broken(why, _) => why,
            Missed::Dropped => return Err("the server let this client go".into()),
        };
        eprintln!("rusty-mux: staying on SSH: {why}");
        match take_over(ssh.to_owned(), plan(), &NEVER) {
            Ok(back) => Ok(Upgraded::Ssh(back)),
            Err(Missed::Dropped) => Err("the server let this client go".into()),
            Err(Missed::Retry(why) | Missed::Broken(why, _)) => Err(why),
        }
    }

    /// The local terminal's size, or `fallback` when it has none: a pty
    /// nobody sized reports 0x0.
    fn window_size(term: &Term, fallback: Size) -> Size {
        term.window_size()
            .ok()
            .and_then(|w| Size::new(w.cols, w.rows).ok())
            .unwrap_or(fallback)
    }

    /// Reads messages from `conn` into the main loop until it ends, then
    /// sends `ended`.
    fn read(
        mut conn: Conn<UnixStream>,
        tx: &Sender<Input>,
        wrap: impl Fn(Message) -> Input,
        ended: Input,
    ) {
        while let Ok(message) = conn.recv() {
            if tx.send(wrap(message)).is_err() {
                return;
            }
        }
        let _ = tx.send(ended);
    }

    /// The file `RUSTY_MUX_KEYLOG` names, created for the log; `None` when
    /// it is unset. See [`create_private`].
    /// Whether `RUSTY_MUX_PREDICT` leaves predictive echo on: unset or
    /// `on`, and `off` turns it off.
    fn predicting() -> Result<bool, String> {
        match std::env::var_os("RUSTY_MUX_PREDICT") {
            None => Ok(true),
            Some(v) if v == "on" => Ok(true),
            Some(v) if v == "off" => Ok(false),
            Some(v) => Err(format!("RUSTY_MUX_PREDICT is {v:?}, not on or off")),
        }
    }

    fn keylog() -> Result<Option<std::fs::File>, String> {
        let Some(path) = std::env::var_os("RUSTY_MUX_KEYLOG") else {
            return Ok(None);
        };
        let path = Path::new(&path);
        let file = create_private(path)
            .map_err(|e| format!("RUSTY_MUX_KEYLOG {}: {e}", path.display()))?;
        eprintln!(
            "rusty-mux: logging every key typed, passwords included, to {}",
            path.display()
        );
        Ok(Some(file))
    }

    /// Reads the keyboard into the main loop until `stop`; an empty read
    /// means the keyboard is gone. Each read goes to `keylog` too, as a
    /// line of hex; logging stops at the first failed write, since the
    /// terminal is raw and has nowhere to report it.
    fn keyboard(
        tx: Sender<Input>,
        stop: Arc<AtomicBool>,
        mut keylog: Option<std::fs::File>,
    ) -> JoinHandle<()> {
        std::thread::spawn(move || {
            let term = Term::new();
            let mut buf = [0u8; 4096];
            while !stop.load(Ordering::Acquire) {
                let n = match term.poll_readable(Some(TICK)) {
                    Ok(false) => continue,
                    Ok(true) => term.read_chunk(&mut buf).unwrap_or(0),
                    Err(_) => 0,
                };
                if let Some(file) = keylog.as_mut() {
                    let hex: String = buf[..n].iter().map(|b| format!("{b:02x} ")).collect();
                    if writeln!(file, "{}", hex.trim_end()).is_err() {
                        keylog = None;
                    }
                }
                if tx.send(Input::Keys(buf[..n].to_vec())).is_err() || n == 0 {
                    return;
                }
            }
        })
    }

    /// How long the whole exit waits for connection readers to end.
    const EXIT_JOIN: Duration = Duration::from_secs(2);
    /// How long dropping one connection in a running client waits for its
    /// reader, so a stuck one cannot stall the screen.
    const LIVE_JOIN: Duration = Duration::from_millis(250);
    /// When the exit stops waiting for readers: one budget for all of them,
    /// set once the client starts to leave.
    static EXIT_BY: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();

    /// Joins a reader that ends when its socket is shut, but not for ever.
    /// On Windows shutting a socket does not wake a blocked read, so a
    /// server that keeps the connection open would hang the exit; the
    /// reader is left to the process end instead. At exit every join shares
    /// the [`EXIT_JOIN`] budget; before it each waits at most [`LIVE_JOIN`].
    fn join_within(reader: JoinHandle<()>) {
        let deadline = EXIT_BY
            .get()
            .copied()
            .unwrap_or_else(|| Instant::now() + LIVE_JOIN);
        while !reader.is_finished() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        if reader.is_finished() {
            let _ = reader.join();
        }
    }

    /// Undoes the modes a block's program may have set on this terminal,
    /// then leaves raw mode.
    fn restore(term: &mut Term) {
        let mut stdout = std::io::stdout();
        if let Err(err) = stdout.write_all(RESTORE).and_then(|()| stdout.flush()) {
            eprintln!("rusty-mux: resetting the terminal: {err}");
        }
        if let Err(err) = term.leave_raw() {
            eprintln!("rusty-mux: restoring the terminal: {err:?}");
        }
    }

    /// One block's connection and its local copy of the block's terminal.
    struct Pane {
        /// Which connection to its block this is.
        generation: u64,
        block: BlockId,
        /// How to take this connection's client over after a lost path.
        takeover: Option<Takeover>,
        /// The block's close came on this connection, after its last output.
        closed: bool,
        stream: UnixStream,
        conn: Conn<UnixStream>,
        next: u64,
        attach: u64,
        /// Assembles the attach checkpoint until Ready.
        receiver: Option<Receiver>,
        term: Option<(Grid, AnsiParser)>,
        /// The pending lease request, if any.
        asking: Option<u64>,
        /// Keys typed while the lease is asked for, sent once it is held.
        waiting: Vec<Vec<u8>>,
        leased: bool,
        /// Continues a client that may still hold the block's lease on the
        /// server: until [`App::lease`] settles it, asked for again in
        /// focus, given back out of it.
        retained: bool,
        /// The size last asked for, until the block reports a resize.
        sizing: Option<Size>,
        reader: Option<JoinHandle<()>>,
        /// Guesses typed keys' echo, when the connection can check them.
        predict: Option<Predictor>,
        gate: Gate,
        /// Whether the server lists this block's workspace, on this
        /// connection: [`Features::WORKSPACE`] over [`Features::BLOCK_CALL`].
        workspace: bool,
        /// Whether it also tells what is in it: [`Features::WORKSPACE_STATUS`].
        status: bool,
        /// Whether `terminal.workspace-touched-by` may be asked: the server
        /// grants [`Features::WORKSPACE_ATTRIBUTION`] and `RUSTY_MUX_ATTRIBUTION`
        /// is not `off` (on by default since the builder-layout check, Q111).
        attributed: bool,
        /// Whether the server re-runs this block's command: `terminal.rerun`
        /// needs [`Features::BLOCK_CALL`] over [`Features::HOLD`].
        rerun: bool,
        /// The re-run asked for and not yet answered: its refusal (the
        /// program still runs, say) is not the lease's.
        rerunning: Option<u64>,
        /// Whether it starts a block in this block's workspace:
        /// [`Features::LAUNCH_IN_WORKSPACE`] over [`Features::LAUNCH`] (D378).
        opening: bool,
        /// The request that started a block there, until it is answered.
        opened_req: Option<u64>,
        /// The workspace listings asked for and not yet answered: a tree
        /// closed and opened again leaves its first one outstanding, and its
        /// refusal is not the lease's. No more than [`LISTINGS`] are asked
        /// for until one is answered.
        listings: Vec<u64>,
    }

    /// How many workspace listings a block's connection remembers asking
    /// for, until each is answered.
    const LISTINGS: usize = 8;

    /// A line on the focused block's bottom row about its re-run (card
    /// #1635): the question before a paid run (`asking`), or why the server
    /// refused. The next key answers or dismisses it.
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct RerunLine {
        block: BlockId,
        text: String,
        asking: bool,
    }

    impl RerunLine {
        /// The question before starting `who`'s run again: a paid run from
        /// one key, so it names the agent and card. No saved conversation is
        /// captured yet, so only a clean start is offered.
        fn ask(block: BlockId, who: &AgentMeta) -> Self {
            Self {
                block,
                text: format!(
                    "y = start a paid, clean run of {} ({}) for card {}; any other key cancels",
                    who.agent, who.role, who.card
                ),
                asking: true,
            }
        }

        fn refused(block: BlockId, reason: &str) -> Self {
            Self {
                block,
                text: format!("Not re-run: {reason}  (any key)"),
                asking: false,
            }
        }
    }

    /// The workspace tree open over `block`, and the listing request it
    /// waits on.
    struct Exploring {
        block: BlockId,
        explorer: Explorer,
        req: Option<u64>,
        /// The change marks and the stat of the cursor's row, asked for.
        touched_req: Option<u64>,
        /// That request is `-touched-by`, not `-touched`.
        by_ask: bool,
        stat_req: Option<u64>,
        /// The block the tree was opened over, which has the focus again when
        /// it closes after a switch to another block of its card.
        origin: BlockId,
        /// Waiting for the lease on `block` before the first listing.
        lease_wait: bool,
        /// A peer block, read under a lease taken only for listing (D380):
        /// `c` and `o` act on a block's shell or workspace, so they are
        /// refused here. Copying a path is the client's own.
        view_only: bool,
        /// A `cd` waiting for the user's `y`: the directory and the line to
        /// type, shown first so the user sees what goes into the shell.
        cd: Option<(String, Vec<u8>)>,
    }

    impl Pane {
        fn send(&mut self, make: impl FnOnce(u64) -> Message) -> u64 {
            let req = self.next;
            self.next += 1;
            // A failed send ends the reader too, which reports it.
            let _ = self.conn.send(&make(req));
            req
        }

        /// Keys typed into this block: sent if it holds the lease, kept
        /// until it does while asked for, up to [`WAITING`] bytes, else
        /// dropped as the server would refuse them.
        fn typed(&mut self, data: Vec<u8>) {
            if self.leased {
                return self.type_in(data);
            }
            let kept: usize = self.waiting.iter().map(Vec::len).sum();
            match (self.asking.is_some(), kept + data.len() <= WAITING) {
                (true, true) => self.waiting.push(data),
                (true, false) => bell(),
                (false, _) => {}
            }
        }

        /// Sends typed `data` to the block and predicts its echo, timing
        /// the path with a `Sync` when one is due.
        fn type_in(&mut self, data: Vec<u8>) {
            let block = self.block;
            let now = Instant::now();
            if self.predict.is_some() && self.gate.due(now) {
                let req = self.send(|req| Message::Sync { req });
                self.gate.sent(req, now);
            }
            let req = self.next;
            if let (Some(predict), Some((grid, _))) = (self.predict.as_mut(), self.term.as_ref()) {
                predict.key(req, &data, grid);
            }
            self.send(|req| Message::Input { req, block, data });
        }

        /// Drops the predictions: the block's screen, size or lease changed.
        fn unpredict(&mut self) {
            if let Some(predict) = self.predict.as_mut() {
                predict.reset();
            }
        }

        /// Applies a message from the block's connection.
        fn take(&mut self, block: BlockId, message: Message) -> Result<Change, String> {
            match message {
                Message::Checkpoint {
                    block: b,
                    offset,
                    total,
                    data,
                } if b == block => {
                    let receiver = self.receiver.as_mut().ok_or("checkpoint after ready")?;
                    receiver
                        .push(offset, total, &data)
                        .map_err(|e| format!("bad checkpoint: {e}"))?;
                }
                Message::Ready { block: b } if b == block => {
                    let receiver = self.receiver.take().ok_or("ready twice")?;
                    let term = receiver
                        .finish()
                        .map_err(|e| format!("bad checkpoint: {e}"))?;
                    self.term = Some(term);
                    self.unpredict();
                    return Ok(Change::Ready);
                }
                Message::Output { block: b, data } if b == block => {
                    if let Some((grid, parser)) = self.term.as_mut() {
                        match self.predict.as_mut() {
                            Some(predict) => predict.output(parser, grid, &data),
                            None => parser.advance(grid, &data),
                        }
                    }
                    return Ok(Change::Output(data));
                }
                Message::EchoAck { block: b, req } if b == block => {
                    if let (Some(predict), Some((grid, _))) = (self.predict.as_mut(), &self.term) {
                        predict.ack(req, grid);
                    }
                }
                Message::EchoMode { block: b, mode } if b == block => {
                    if let Some(predict) = self.predict.as_mut() {
                        predict.mode(mode);
                    }
                }
                // The TUI has no clipboard policy to opt in with (handoff
                // D309), so a program's read is denied at once: it gets an
                // empty answer, not a wait (C54).
                Message::ClipboardRead {
                    block: b,
                    selection,
                } if b == block => {
                    self.send(|req| Message::ClipboardReply {
                        req,
                        block,
                        selection,
                        data: None,
                    });
                }
                Message::Event {
                    event: Event::BlockResized { block: b, size },
                    ..
                } if b == block => {
                    if let Some((grid, _)) = self.term.as_mut() {
                        grid.resize(size.cols().into(), size.rows().into());
                    }
                    self.sizing = None;
                    self.unpredict();
                }
                Message::Event {
                    event: Event::BlockClosed { block: b },
                    ..
                } if b == block => return Ok(Change::Closed),
                Message::Done { req, .. } if self.gate.awaits(req) => {
                    self.gate.answered(Instant::now());
                }
                Message::Done { req, .. } if self.rerunning == Some(req) => {
                    self.rerunning = None;
                    return Ok(Change::Reran(Ok(())));
                }
                Message::Failed { req, reason, .. } if self.rerunning == Some(req) => {
                    self.rerunning = None;
                    return Ok(Change::Reran(Err(reason)));
                }
                Message::Done { req, .. } if self.asking == Some(req) => {
                    self.asking = None;
                    self.leased = true;
                    for data in std::mem::take(&mut self.waiting) {
                        self.type_in(data);
                    }
                    return Ok(Change::Leased);
                }
                Message::Failed { req, reason, .. } if req == self.attach => {
                    return Ok(Change::Refused(reason));
                }
                // The listing is the tree's: a refusal of it says nothing
                // of the lease.
                Message::Text { req, text } if self.listings.contains(&req) => {
                    self.listings.retain(|r| *r != req);
                    return Ok(Change::Listed(req, Ok(text)));
                }
                Message::Failed { req, reason, .. } if self.listings.contains(&req) => {
                    self.listings.retain(|r| *r != req);
                    return Ok(Change::Listed(req, Err(reason)));
                }
                Message::Done {
                    req,
                    created: Some(id),
                } if self.opened_req == Some(req) => {
                    self.opened_req = None;
                    return Ok(Change::Started(BlockId::from_uuid(id)));
                }
                // Refused by its own reason, which says nothing of the lease.
                Message::Failed { req, reason, .. } if self.opened_req == Some(req) => {
                    self.opened_req = None;
                    return Ok(Change::StartRefused(reason));
                }
                Message::Failed { req, reason, .. } => {
                    // A refused lease, or input after losing it.
                    if self.asking == Some(req) {
                        self.asking = None;
                        self.waiting.clear();
                        self.unpredict();
                        return Ok(Change::LeaseRefused(reason));
                    }
                    let was = std::mem::take(&mut self.leased);
                    self.unpredict();
                    if was {
                        return Ok(Change::Unleased);
                    }
                }
                _ => {}
            }
            Ok(Change::None)
        }

        fn hang_up(&self) {
            let _ = self.stream.shutdown(Shutdown::Both);
        }

        fn size(&self) -> Option<Size> {
            let (grid, _) = self.term.as_ref()?;
            Size::new(
                u16::try_from(grid.cols).ok()?,
                u16::try_from(grid.rows).ok()?,
            )
            .ok()
        }
    }

    /// What a block's message changed, for the screen.
    enum Change {
        None,
        /// The attach checkpoint is in: the block can be drawn.
        Ready,
        Output(Vec<u8>),
        Leased,
        /// The block closed; told on its own connection after its last
        /// output, so that output is shown first.
        Closed,
        /// The server would not attach the block.
        Refused(String),
        /// The workspace listing asked for was answered, or refused.
        Listed(u64, Result<String, String>),
        /// The re-run asked for was done, or refused.
        Reran(Result<(), String>),
        /// The block started in this block's workspace, which now exists.
        Started(BlockId),
        /// The server refused to start it.
        StartRefused(String),
        /// The server refused the lease asked for.
        LeaseRefused(String),
        /// The lease was lost.
        Unleased,
    }

    /// What the local terminal shows.
    #[derive(PartialEq)]
    enum Shown {
        Nothing,
        /// One block's raw output.
        Passing(BlockId),
        /// Several blocks, composed; the last frame drawn.
        Composed(Option<Frame>),
    }

    struct App {
        socket: PathBuf,
        /// Brings back a lost path, when the client can.
        rejoiner: Option<Rejoiner>,
        /// Asks for signs of life, when the client can bring a path back.
        beat: Option<Beat>,
        /// When a path that can tell last heard the server.
        pulse: Pulse,
        /// Moving back onto the UDP path given up for SSH.
        standby: Standby,
        /// Actions held during a move that lost the path, taken once it is
        /// back.
        held: Vec<Aimed>,
        /// Keys that were waiting on a block's lease when a move started or
        /// the path was lost, with that block: taken ahead of the held
        /// actions, and only if the block still has the focus then.
        kept: Option<(BlockId, Vec<u8>)>,
        /// How to take the control connection's client over.
        me: Option<Takeover>,
        lost: Option<Lost>,
        /// The lost path's connections, until their clients are taken over.
        abandoned: Option<Abandoned>,
        /// The blocks' connections to take over once the path is back.
        resumes: HashMap<BlockId, Takeover>,
        tx: Sender<Input>,
        control_stream: UnixStream,
        control: Conn<UnixStream>,
        /// Reads the control connection.
        reader: Option<JoinHandle<()>>,
        /// Control connections opened after the first, to tell a stale
        /// one's messages apart.
        joined: u64,
        /// Whether typed keys' echo may be predicted: `RUSTY_MUX_PREDICT`.
        predicting: bool,
        next: u64,
        /// Whether the server answers List.
        inspect: bool,
        /// Whether the server keeps layouts; without, only the first block
        /// shows.
        layouts: bool,
        /// Whether the server edits layouts: [`Features::LAYOUT_EDIT`].
        editing: bool,
        /// Whether the server floats blocks: [`Features::FLOATS`].
        floating: bool,
        /// Whether the server keeps each window's focus, which this client
        /// then follows: [`Features::FOCUS`].
        focusing: bool,
        /// The server takes client actions: [`Features::CLIENT_ACTIONS`] (C44).
        acting: bool,
        follow: Follow,
        /// The window's session, whose active window this client follows.
        session: Option<SessionId>,
        /// A List asked for, with the answer so far.
        listing: Option<Listing>,
        /// What the next List is to answer, asked while one is in flight.
        wanted: Wants,
        /// Whether the window was closed, so an empty layout ends the
        /// client rather than showing an empty window.
        gone: bool,
        window: Option<WindowId>,
        layout: Option<Layout>,
        zoomed: Option<BlockId>,
        /// The window's floating blocks, back to front.
        floats: Vec<Float>,
        focus: BlockId,
        panes: HashMap<BlockId, Pane>,
        keys: Keys,
        area: Size,
        shown: Shown,
        /// The focused block's history is on screen (after a prompt jump),
        /// so it is composed, never passed through.
        browsing: bool,
        /// Find is open on the focused block.
        finding: Option<Find>,
        /// The workspace tree is open over the focused block.
        exploring: Option<Exploring>,
        /// The pairing overlay is open over the focused block (C57).
        pairing: Option<Pair>,
        /// Reads the environment for the pairing settings; a test swaps it.
        pair_env: fn(&str) -> Option<String>,
        /// The pending split, whose new block takes the focus.
        split: Option<u64>,
        /// The split's new block, until the layout shows it.
        arriving: Option<BlockId>,
        /// The card each block is worked for, as the last List told.
        cards: HashMap<BlockId, String>,
        /// Who works each agent's block, for the re-run's confirmation.
        agents: HashMap<BlockId, AgentMeta>,
        /// The re-run's confirmation, or why it was refused, on the focused
        /// block's bottom row until the next key (card #1635).
        rerun_line: Option<RerunLine>,
        /// Block connections opened so far, to tag each.
        opened: u64,
        /// The input modes last mirrored from the focused block while
        /// composed.
        mirrored: Option<Vec<u8>>,
        /// Predictions drawn over the passing block since its last output.
        passed: Option<Passed>,
        /// Whether the terminal's cursor may have a colour other than its
        /// own: one a composed frame gave it, or any while a block passes
        /// through, since its program's OSC 12 reaches the terminal as it is
        /// (even one equal to the grid's default). Kept apart from the
        /// panes, which may be gone by the time the view changes.
        coloured: bool,
        /// The bytes the last view change or composed draw wrote, for tests.
        #[cfg(test)]
        handed: Vec<u8>,
        /// Filters the passing block's raw output.
        no_win32: NoWin32Input,
        /// A layout change held back while blocks it drops drain.
        pending: Option<Pending>,
        /// Detaching once no keys wait on a lease, or by this at the latest.
        detaching: Option<Instant>,
        ended: Option<Ended>,
    }

    /// A List asked for while running.
    struct Listing {
        req: u64,
        wants: Wants,
        entries: Vec<Message>,
    }

    /// What a List is asked for: one answers every reason given meanwhile.
    #[derive(Debug, Clone, Copy)]
    enum Why {
        /// The session's active window moved to this one: show it.
        Show(WindowId),
        /// The layout is empty: whether any block is left in the window,
        /// detached from its layout, or the window shows nothing for good.
        Blocks,
    }

    /// The reasons for one List, gathered. Only the latest window to show
    /// counts.
    #[derive(Debug, Default, Clone, Copy)]
    struct Wants {
        show: Option<WindowId>,
        blocks: bool,
    }

    impl Wants {
        fn add(&mut self, why: Why) {
            match why {
                Why::Show(window) => self.show = Some(window),
                Why::Blocks => self.blocks = true,
            }
        }

        fn is_empty(&self) -> bool {
            self.show.is_none() && !self.blocks
        }

        /// Adds the reasons of `older`, asked before these.
        fn merge(&mut self, older: Wants) {
            self.show = self.show.or(older.show);
            self.blocks |= older.blocks;
        }
    }

    /// A layout change that drops shown blocks. The server tells it on the
    /// control connection, which is not ordered with the blocks' own; so
    /// the old layout stays on screen until each dropped block's connection
    /// has told its close (after its last output) or ended, or [`GRACE`]
    /// runs out.
    struct Pending {
        layout: Option<Layout>,
        zoomed: Option<BlockId>,
        /// The floats told since: they go with the layout, after the old
        /// one's last drawing.
        floats: Option<Vec<Float>>,
        /// The server's focus, announced since.
        focus: Option<BlockId>,
        leaving: Vec<BlockId>,
        by: Instant,
    }

    impl App {
        /// The main loop: until something ends it, take keys and server
        /// messages and redraw.
        fn serve(&mut self, term: &Term, inbox: &Inbox<Input>) -> Ended {
            loop {
                match inbox.recv_timeout(TICK) {
                    Ok(input) => self.take(input),
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => return Ended::Disconnected,
                }
                while let Ok(input) = inbox.try_recv() {
                    self.take(input);
                }
                if self.keys.stale(Instant::now()) {
                    for action in self.keys.settle() {
                        self.typed(action);
                    }
                }
                let area = window_size(term, self.area);
                if area != self.area {
                    self.area = area;
                    self.sync();
                }
                self.draw();
                self.beat();
                if self
                    .pending
                    .as_ref()
                    .is_some_and(|p| Instant::now() >= p.by)
                {
                    self.settle();
                }
                if let Some(ended) = self.ended.take() {
                    return ended;
                }
            }
        }

        /// The keyboard ended: what the keymap holds is typed, then the
        /// client detaches as by Ctrl-] d. Behind actions held through a
        /// lost path the detach is held too, in order, so they are taken
        /// when the path is back; a failed attempt ends the client (see
        /// [`App::retry`]).
        fn end_of_input(&mut self) {
            for action in self.keys.finish() {
                self.typed(action);
            }
            if self.held.is_empty() {
                return self.typed(Action::Detach);
            }
            if detaching(&self.held) || self.detaching.is_some() {
                return;
            }
            if let Some(aimed) = self.aim(Action::Detach) {
                self.held.push(aimed);
            }
        }

        fn take(&mut self, input: Input) {
            match input {
                // The keyboard ended: what is held for more keys is typed,
                // then the client detaches as by Ctrl-] d, once keys waiting
                // on a lease or a move are sent, or at its time.
                Input::Keys(bytes) if bytes.is_empty() => self.end_of_input(),
                Input::Keys(bytes) if self.rerun_line.is_some() => self.rerun_answered(&bytes),
                Input::Keys(bytes) if self.finding.is_some() => self.found(&bytes),
                Input::Keys(bytes) if self.exploring.is_some() => self.explored(&bytes),
                Input::Keys(bytes) if self.pairing.is_some() => self.paired(&bytes),
                Input::Keys(bytes) => {
                    for action in self.keys.feed(&bytes) {
                        self.typed(action);
                    }
                }
                // From a control connection given up on.
                Input::Control(..) | Input::ControlEnded(_) if self.lost.is_some() => {}
                Input::Control(joined, message) if joined == self.joined => {
                    if let Some(beat) = self.beat.as_mut() {
                        beat.heard = Instant::now();
                    }
                    self.on_control(message)
                }
                Input::Control(..) => {}
                // The server closes every connection when it goes; a
                // block's own is left to report it, after its last output.
                Input::ControlEnded(joined) if joined != self.joined => {}
                Input::ControlEnded(_) if !self.panes.is_empty() => {}
                Input::ControlEnded(_) => self.broke(Ended::Disconnected),
                Input::Pane(tag, message) => {
                    self.on_pane(tag, message);
                    self.detach_when_sent(Instant::now());
                }
                // Only asked for while lost.
                Input::Rejoined(_) if self.lost.is_none() => {}
                Input::Rejoined(Ok(back)) => self.rejoined(back),
                Input::Rejoined(Err(Missed::Retry(why))) => self.retry(why),
                Input::Rejoined(Err(Missed::Dropped)) => self.end(Ended::Dropped),
                Input::Rejoined(Err(Missed::Broken(why, _))) => {
                    self.end(Ended::Failed(format!("reconnecting: {why}")))
                }
                Input::Moved(moved) => self.moved(moved),
                Input::PaneEnded(tag) if self.current(tag) => {
                    let block = tag.0;
                    let leaving = self
                        .pending
                        .as_ref()
                        .is_some_and(|p| p.leaving.contains(&block));
                    let closed = self.panes.get(&block).is_some_and(|p| p.closed);
                    match leaving || closed {
                        true => self.drained(block),
                        // A block this client still shows lost its connection.
                        false => self.broke(Ended::Disconnected),
                    }
                }
                // A connection this client already hung up on.
                Input::PaneEnded(_) => {}
            }
        }

        /// A connection failed: the path is lost if the client can bring
        /// it back, else the client stops with `ended`.
        fn broke(&mut self, ended: Ended) {
            match self.rejoiner.is_some() {
                true => self.lose(false),
                false => self.end(ended),
            }
        }

        /// Asks for a sign of life every [`BEAT`], and counts the path lost
        /// after [`DEAD`] without one, or after [`SILENT`] on a path that
        /// hears the server's keepalives; brings a lost one back when due.
        fn beat(&mut self) {
            let now = Instant::now();
            self.detach_when_sent(now);
            if let Some(lost) = self.lost.as_mut() {
                if lost.retry.is_some_and(|at| now >= at) {
                    lost.retry = None;
                    self.ask_back();
                }
                return;
            }
            if self.standby.late(now) {
                self.give_up_move();
            }
            let Some(beat) = self.beat.as_mut() else {
                return;
            };
            let silent = self
                .pulse
                .last()
                .is_some_and(|heard| now.saturating_duration_since(heard) >= SILENT);
            if silent || now.duration_since(beat.heard) >= DEAD {
                self.lose(false);
            } else if now.duration_since(beat.asked) >= BEAT {
                beat.asked = now;
                self.request(|req| Message::Sync { req });
            } else {
                self.move_back(now);
            }
        }

        /// Moves every client back onto the UDP path given up for SSH,
        /// once that path hears the server again, make before break as a
        /// lost path is brought back; the SSH path stays in use until then.
        /// A client that stayed on SSH from the start asks the server for
        /// a new association instead, and moves once the server offers one.
        fn move_back(&mut self, now: Instant) {
            let standby = &self.standby;
            if !matches!(standby.moving, Moving::Idle) || now < standby.next {
                return;
            }
            if self.detaching.is_some() {
                return;
            }
            let last = standby.pulse.last();
            let heard = last.is_some_and(|heard| now.saturating_duration_since(heard) < SILENT);
            if heard {
                self.move_onto(Onto::Standby);
            } else if standby.asks || last.is_some() {
                // A silent path in standby may be gone from the server, past
                // its `--udp-idle`: a new association is asked for as well.
                self.standby.moving = Moving::Asked(self.next);
                self.request(|req| Message::OpenDatagram { req });
            }
        }

        /// The server answered the request for a new association.
        fn offered(&mut self, offer: Option<Onto>) {
            self.standby.moving = Moving::Idle;
            match offer {
                Some(onto) => self.move_onto(onto),
                None => self.wait_to_move(),
            }
        }

        /// Whether `req` is the List asked for while running.
        fn listing(&self, req: u64) -> bool {
            self.listing.as_ref().is_some_and(|l| l.req == req)
        }

        /// Asks for a List for `why`. One in flight answers it only if
        /// asked before it, so then the next List, sent once that one is
        /// in, does.
        fn list(&mut self, why: Why) {
            self.wanted.add(why);
            self.list_wanted();
        }

        /// Sends a List for what is wanted, unless one is in flight.
        fn list_wanted(&mut self) {
            if self.listing.is_some() || self.wanted.is_empty() {
                return;
            }
            let req = self.request(|req| Message::List { req });
            // 0: not sent, the path being down; still wanted.
            if req != 0 {
                self.listing = Some(Listing {
                    req,
                    wants: std::mem::take(&mut self.wanted),
                    entries: Vec::new(),
                });
            }
        }

        /// The window this client shows once the Lists asked for are in.
        fn heading(&self) -> Option<WindowId> {
            let listing = self.listing.as_ref().and_then(|l| l.wants.show);
            self.wanted.show.or(listing).or(self.window)
        }

        /// The List asked for while running is in.
        fn listed(&mut self) {
            let Some(Listing { wants, entries, .. }) = self.listing.take() else {
                return;
            };
            // A window to show was asked for since: this answer is stale,
            // and the next one answers all.
            if self.wanted.show.is_some() {
                self.wanted.blocks |= wants.blocks;
                return self.list_wanted();
            }
            let shown = wants
                .show
                .is_some_and(|window| self.show_window(window, entries.clone()));
            // A window shown anew asks again once its layout is in, if empty.
            if wants.blocks && !shown {
                self.blocks_left(&entries);
            }
            self.list_wanted();
        }

        /// Ends the client if its layout is empty and `entries` list no
        /// block left in its window.
        fn blocks_left(&mut self, entries: &[Message]) {
            let window = self.window;
            let left = entries.iter().any(|m| {
                matches!(m, Message::Entry { entry: Entry::Block { window: w, .. }, .. }
                    if Some(*w) == window)
            });
            if !left && self.layout.is_none() {
                self.end(Ended::Closed);
            }
        }

        /// Shows `window`, the session's active one now, as `entries` tell
        /// it, focus and all. Whether it was: not if gone meanwhile.
        fn show_window(&mut self, window: WindowId, entries: Vec<Message>) -> bool {
            // Gone meanwhile: its close is told, or the next change is.
            let Some(shape) = shape_of(entries, window) else {
                return false;
            };
            self.window = Some(window);
            self.gone = false;
            self.relayout(shape.layout, shape.zoomed);
            self.refloat(shape.floats);
            self.cards = shape.cards.into_iter().collect();
            self.agents = shape.agents.into_iter().collect();
            self.take_focus(shape.focused);
            true
        }

        /// Whether `req` asked for the new association awaited.
        fn asked(&self, req: u64) -> bool {
            matches!(self.standby.moving, Moving::Asked(asked) if asked == req)
        }

        /// Asks for every client to be taken over on `onto`.
        /// What is typed meanwhile is held; first each block's old
        /// connection is drained (see [`Drain`]).
        fn move_onto(&mut self, onto: Onto) {
            // A block that cannot be taken over would be left on SSH; a
            // client detaching is about to stop, and would only take keys
            // still to send off the connections it detaches.
            let stuck = self.panes.values().any(|p| p.takeover.is_none());
            if self.rejoiner.is_none() || stuck || self.detaching.is_some() {
                return;
            }
            self.kept = self.unsent();
            let syncs = self
                .panes
                .values_mut()
                .map(|pane| (pane.block, pane.send(|req| Message::Sync { req })))
                .collect();
            let drain = Drain {
                onto,
                syncs,
                by: Instant::now() + HANDSHAKE,
            };
            self.standby.moving = Moving::Taking(Taking {
                drain: Some(drain),
                ..Taking::default()
            });
            self.synced(None);
        }

        /// A `Sync` asked for by a move was answered, if `answered`: once
        /// every block's was, asks for the clients to move.
        fn synced(&mut self, answered: Option<(BlockId, u64)>) {
            let Some(onto) = self.standby.synced(answered) else {
                return;
            };
            let resumes: Option<Vec<_>> = self
                .panes
                .values()
                .map(|pane| Some((pane.block, pane.takeover?)))
                .collect();
            let (Some(resumes), Some(rejoiner), Some(me)) = (resumes, &self.rejoiner, self.me)
            else {
                return self.give_up_move();
            };
            rejoiner.ask(Ask::Move(
                onto,
                Plan {
                    me,
                    next: self.next,
                    window: self.window.filter(|_| self.inspect),
                    resumes,
                },
            ));
        }

        /// Gives up a move still draining: what it held is taken on the
        /// path in use, and the next try waits.
        fn give_up_move(&mut self) {
            let held = self.standby.undrain().unwrap_or_default();
            self.wait_to_move();
            self.replay(held);
        }

        /// No move for a while, longer after each failed one,
        /// as [`backoff`] says.
        fn wait_to_move(&mut self) {
            self.standby.wait(Instant::now());
        }

        /// A move onto UDP is done or failed: see [`Standby::finish`].
        fn moved(&mut self, moved: Result<Back, Missed>) {
            let (after, held) = self.standby.finish(moved, Instant::now());
            match after {
                After::Install(back) => {
                    self.held = held;
                    self.rejoined(back);
                }
                After::Stay => self.replay(held),
                After::Lose(me) => {
                    self.me = me.or(self.me);
                    self.held = held;
                    self.lose(me.is_some());
                }
                After::End => self.end(Ended::Dropped),
            }
        }

        /// Keys typed while a lease was asked for, taken off the path being
        /// left so they go ahead of the actions held for the next one: the
        /// focused block's, with that block, any other block's (typed
        /// before the focus moved on) dropped with a bell.
        fn unsent(&mut self) -> Option<(BlockId, Vec<u8>)> {
            let focus = self.focus;
            let mut keys = None;
            for (block, pane) in &mut self.panes {
                let waiting = std::mem::take(&mut pane.waiting);
                match (waiting.is_empty(), *block == focus) {
                    (true, _) => {}
                    (false, true) => keys = Some((*block, waiting.concat())),
                    (false, false) => bell(),
                }
            }
            keys
        }

        /// Takes the kept keys, then actions held during a move, in order,
        /// up to a detach. The keys go only to the block they were typed
        /// into, if it still has the focus: the layout the path came back
        /// with may have moved it, and they would reach the wrong program.
        /// Each held action is taken only on the block it was aimed at, a
        /// focus change only onto a block still shown.
        fn replay(&mut self, held: Vec<Aimed>) {
            if let Some((block, keys)) = self.kept.take() {
                match (block == self.focus, self.panes.get_mut(&block)) {
                    (true, Some(pane)) => pane.typed(keys),
                    _ => bell(),
                }
            }
            for Aimed { at, action } in held {
                match action {
                    Action::Detach => return self.detach(),
                    action
                        if action.moves_focus() && self.visible().iter().any(|(b, _)| *b == at) =>
                    {
                        self.focus_on(at);
                        self.sync();
                    }
                    action if at == self.focus && !action.moves_focus() => self.act(action),
                    _ => bell(),
                }
            }
        }

        /// Stops listening to every connection, keeping what it takes to
        /// continue each, and asks for the path back, trying the SSH
        /// forward in use first if `keep`.
        fn lose(&mut self, keep: bool) {
            if self.lost.is_some() {
                return;
            }
            // No client moved yet: what the move held waits for the path.
            if let Some(held) = self.standby.undrain() {
                self.held = held;
            }
            if !self.standby.lose() {
                return;
            }
            if let Some(keys) = self.unsent() {
                self.kept = Some(keys);
            }
            let panes: Vec<Pane> = self.panes.drain().map(|(_, pane)| pane).collect();
            self.resumes = panes
                .iter()
                .filter_map(|pane| Some((pane.block, pane.takeover?)))
                .collect();
            self.abandoned = Some(Abandoned {
                reader: self.reader.take(),
                panes,
            });
            // The layout is asked for again once the path is back.
            self.pending = None;
            self.lost = Some(Lost {
                tries: 0,
                why: None,
                retry: None,
                keep,
            });
            self.ask_back();
        }

        /// Asks for a fresh path, with every client to take over on it.
        fn ask_back(&mut self) {
            let (Some(rejoiner), Some(me)) = (&self.rejoiner, self.me) else {
                self.end(Ended::Dropped);
                return;
            };
            let keep = self.lost.as_ref().is_some_and(|lost| lost.keep);
            let plan = Plan {
                me,
                next: self.next,
                window: self.window.filter(|_| self.inspect),
                resumes: self.resumes.iter().map(|(b, r)| (*b, *r)).collect(),
            };
            rejoiner.ask(Ask::Fresh(plan, keep));
        }

        /// An attempt to bring the path back failed: try again later,
        /// as [`backoff`] says. Ctrl-] d still detaches meanwhile. A
        /// detach held through a broken move gets one attempt, to detach
        /// the clients it moved; then the client stops, leaving them to
        /// the server's grace.
        fn retry(&mut self, why: String) {
            if detaching(&self.held) {
                return self.end(Ended::Detached);
            }
            let Some(lost) = self.lost.as_mut() else {
                return;
            };
            lost.tries += 1;
            lost.keep = false;
            let wait = backoff(lost.tries);
            lost.retry = Some(Instant::now() + wait);
            // Told if the client stops before the path is back: the
            // terminal shows a block until then.
            lost.why = Some(why);
        }

        /// The path is back, every client taken over: listens to its
        /// connections, takes the layout it read, and shows the blocks
        /// again, each sending its screen with its takeover. Only then are
        /// the old path's connections, and the old path, let go.
        fn rejoined(&mut self, back: Back) {
            self.me = Some(back.me);
            // Past any id the old path used meanwhile, as on a move.
            self.next = self.next.max(back.next);
            // Requests on the old path are never answered: a List asked
            // there is asked again here, and focus requests are forgotten,
            // the server's focus being taken from the path's List.
            self.follow = Follow::default();
            // The workspace tree's listing was asked there too, and its
            // capability and lease are not known here yet: close it.
            self.exploring = None;
            if let Some(listing) = self.listing.take() {
                self.wanted.merge(listing.wants);
            }
            if let Some(window) = back.window.filter(|w| Some(*w) != self.window) {
                self.window = Some(window);
                self.gone = false;
            }
            if let Some(shape) = back.layout {
                (self.layout, self.zoomed) = (shape.layout, shape.zoomed);
                self.floats = shape.floats;
                self.cards = shape.cards.into_iter().collect();
                self.agents = shape.agents.into_iter().collect();
                if let Some(focused) = shape.focused.filter(|_| self.focusing) {
                    self.focus = focused;
                }
                // Blocks may have closed, or the window, unseen meanwhile.
                if self.layout.is_none() && self.layouts && !self.gone {
                    self.wanted.add(Why::Blocks);
                }
                // The session's active window, shown already (see
                // [`view_back`]), overrides any window to show asked before.
                if shape.active.is_some() {
                    self.wanted.show = None;
                }
            }
            self.joined += 1;
            let joined = self.joined;
            let tx = self.tx.clone();
            let conn = back.conn;
            let reader = std::thread::spawn(move || {
                read(
                    conn,
                    &tx,
                    move |m| Input::Control(joined, m),
                    Input::ControlEnded(joined),
                )
            });
            self.reader = Some(reader);
            let old = std::mem::replace(&mut self.control_stream, back.stream);
            self.control = back.writer;
            self.socket = back.socket;
            self.lost = None;
            let now = Instant::now();
            self.beat = Some(Beat {
                asked: now,
                heard: now,
            });
            for opened in back.panes {
                let pane = self.pane(opened);
                self.panes.insert(pane.block, pane);
            }
            self.resumes.clear();
            self.shown = Shown::Nothing;
            self.sync();
            let _ = old.shutdown(Shutdown::Both);
            drop(self.abandoned.take());
            if let Some(rejoiner) = &self.rejoiner {
                rejoiner.ask(Ask::Settle);
            }
            self.list_wanted();
            let held = std::mem::take(&mut self.held);
            self.replay(held);
        }

        /// Whether `tag` is the open connection to its block.
        fn current(&self, (block, generation): Tag) -> bool {
            self.panes
                .get(&block)
                .is_some_and(|p| p.generation == generation)
        }

        /// Takes the window's new layout: at once, or once the shown blocks
        /// it drops have drained (see [`Pending`]).
        fn relayout(&mut self, layout: Option<Layout>, zoomed: Option<BlockId>) {
            let mut staying = layout.as_ref().map(Layout::blocks).unwrap_or_default();
            let told = self.pending.as_ref().and_then(|p| p.floats.as_ref());
            staying.extend(told.unwrap_or(&self.floats).iter().map(|f| f.block));
            let mut leaving: Vec<BlockId> = self
                .panes
                .iter()
                .filter(|(b, p)| !staying.contains(b) && !p.closed)
                .map(|(b, _)| *b)
                .collect();
            let (mut focus, mut floats) = (None, None);
            if let Some(old) = self.pending.take() {
                focus = old.focus;
                floats = old.floats;
                for block in old.leaving {
                    if !leaving.contains(&block) && !staying.contains(&block) {
                        leaving.push(block);
                    }
                }
            }
            self.pending = Some(Pending {
                layout,
                zoomed,
                floats,
                focus,
                by: Instant::now() + GRACE,
                leaving,
            });
            if self.pending.as_ref().is_some_and(|p| p.leaving.is_empty()) {
                self.settle();
            }
        }

        /// Takes the window's new floats. Told with a layout change, they
        /// come after it (a block floated is no longer one that is leaving)
        /// or before it (a float closed or put back in the layout): a float
        /// no longer one, and in no layout yet, is held like a dropped tile
        /// until it has drained or the layout names it.
        fn refloat(&mut self, floats: Vec<Float>) {
            let Some(pending) = self.pending.as_mut() else {
                let dropped: Vec<BlockId> = self
                    .floats
                    .iter()
                    .map(|f| f.block)
                    .filter(|b| !floats.iter().any(|f| f.block == *b))
                    .filter(|b| self.panes.get(b).is_some_and(|p| !p.closed))
                    .filter(|b| !self.layout.as_ref().is_some_and(|l| l.blocks().contains(b)))
                    .collect();
                if dropped.is_empty() {
                    self.floats = floats;
                    return self.sync();
                }
                self.pending = Some(Pending {
                    layout: self.layout.clone(),
                    zoomed: self.zoomed,
                    floats: Some(floats),
                    focus: None,
                    by: Instant::now() + GRACE,
                    leaving: dropped,
                });
                return;
            };
            pending
                .leaving
                .retain(|b| !floats.iter().any(|f| f.block == *b));
            pending.floats = Some(floats);
            if pending.leaving.is_empty() {
                self.settle();
            }
        }

        /// A block's connection told its close, or ended: once drawn, it
        /// is done, and a held layout change may go ahead.
        fn drained(&mut self, block: BlockId) {
            self.draw();
            self.panes.remove(&block);
            let Some(pending) = self.pending.as_mut() else {
                return;
            };
            pending.leaving.retain(|b| *b != block);
            if pending.leaving.is_empty() {
                self.settle();
            }
        }

        /// Applies the held layout change, with what the leaving blocks
        /// last showed drawn first.
        fn settle(&mut self) {
            let Some(pending) = self.pending.take() else {
                return;
            };
            self.draw();
            self.layout = pending.layout;
            self.zoomed = pending.zoomed;
            if let Some(floats) = pending.floats {
                self.floats = floats;
            }
            if let Some(focus) = pending.focus {
                self.focus = focus;
            }
            if self.layout.is_none() && self.layouts && !self.gone {
                self.list(Why::Blocks);
            }
            self.sync();
        }

        /// Detaches once the keys waiting on a lease are sent (or refused),
        /// at most [`HANDSHAKE`] from now: a detach typed after them must
        /// not drop them. Nothing typed meanwhile is taken.
        fn detach(&mut self) {
            self.detaching.get_or_insert(Instant::now() + HANDSHAKE);
            self.detach_when_sent(Instant::now());
        }

        /// Ends a detach under way once no keys wait on a lease, or at `now`
        /// past its time.
        fn detach_when_sent(&mut self, now: Instant) {
            let Some(by) = self.detaching else {
                return;
            };
            // Keys kept off a lost path are still to send once it is back.
            let waiting =
                self.kept.is_some() || self.panes.values().any(|pane| !pane.waiting.is_empty());
            if !waiting || now >= by {
                self.end(Ended::Detached);
            }
        }

        /// Keeps the first reason the client stops.
        fn end(&mut self, ended: Ended) {
            self.ended.get_or_insert(ended);
        }

        fn request(&mut self, make: impl FnOnce(u64) -> Message) -> u64 {
            if self.lost.is_some() {
                bell();
                return 0;
            }
            let req = self.next;
            self.next += 1;
            if self.control.send(&make(req)).is_err() {
                self.broke(Ended::Disconnected);
            }
            req
        }

        /// Takes a typed action, or holds it during a move, and after a
        /// move that lost the path, behind what that move held; either
        /// way aimed at the block it was typed for (see [`Aimed`]).
        fn typed(&mut self, action: Action) {
            // A detach is held or under way already: the client stops
            // either way.
            if detaching(&self.held) || self.detaching.is_some() {
                return bell();
            }
            let Some(aimed) = self.aim(action) else {
                return bell();
            };
            if !self.held.is_empty() && aimed.action != Action::Detach {
                return match self.held.len() < HELD {
                    true => self.held.push(aimed),
                    false => bell(),
                };
            }
            match self.standby.hold(aimed) {
                Held::Now(action) => self.act(action),
                Held::Kept => {}
                Held::Full => bell(),
            }
        }

        /// `action` aimed at the block in focus once what is held is taken;
        /// `None` for a focus change with nowhere to go.
        fn aim(&self, action: Action) -> Option<Aimed> {
            let focus = self
                .held
                .iter()
                .chain(self.standby.held())
                .rev()
                .find(|aimed| aimed.action.moves_focus())
                .map_or(self.focus, |aimed| aimed.at);
            let at = match &action {
                Action::Focus(dir) => screen::neighbor(&self.visible(), focus, *dir)?,
                Action::Cycle => self.next_shown(focus)?,
                _ => focus,
            };
            Some(Aimed { at, action })
        }

        fn act(&mut self, action: Action) {
            let focus = self.focus;
            // An empty window keeps the last focus for want of another: no
            // block of its to act on, nor one detached or of a window left.
            if action.on_focused_block() && !self.shows(focus) {
                return bell();
            }
            // Keys read in the same batch as the command that opened the
            // tree belong to it.
            if let (Some(_), Action::Input(data)) = (&self.exploring, &action) {
                return self.explored(data);
            }
            // So are keys batched after the pairing overlay's own shortcut.
            if let (Some(_), Action::Input(data)) = (&self.pairing, &action) {
                return self.paired(data);
            }
            // And the answer to a re-run's question typed with its key.
            if let (Some(_), Action::Input(data)) = (&self.rerun_line, &action) {
                return self.rerun_answered(data);
            }
            if self.browsing
                && !matches!(
                    action,
                    Action::Prompt { .. } | Action::Find | Action::Explorer | Action::Pair
                )
            {
                self.live();
            }
            match action {
                Action::Prompt { next } => self.prompt(next),
                Action::Find => self.find(),
                Action::Explorer => self.explore(),
                Action::Pair => self.pair(),
                Action::Rerun => self.rerun(),
                Action::Input(data) => {
                    if let Some(pane) = self.panes.get_mut(&focus) {
                        pane.typed(data);
                    }
                }
                Action::Detach => self.detach(),
                Action::Focus(dir) => {
                    match screen::neighbor(&self.visible(), focus, dir) {
                        Some(block) => self.focus_on(block),
                        None => bell(),
                    }
                    self.sync();
                }
                Action::ToggleZoom if !self.layouts => bell(),
                Action::ToggleZoom => match (self.zoomed, self.window) {
                    (None, _) => {
                        self.request(|req| Message::Zoom { req, block: focus });
                    }
                    (Some(_), Some(window)) => {
                        self.request(|req| Message::Unzoom { req, window });
                    }
                    (Some(_), None) => bell(),
                },
                Action::Split { .. } if !self.layouts => bell(),
                Action::Split { beside } => {
                    let side = if beside { Side::Right } else { Side::Down };
                    let req = self.request(|req| Message::Split {
                        req,
                        block: focus,
                        side,
                        launch: Launch::default(),
                    });
                    self.split = Some(req);
                }
                Action::Close => {
                    self.request(|req| Message::CloseBlock { req, block: focus });
                }
                Action::Resize(_) | Action::Swap { .. } | Action::DetachBlock if !self.editing => {
                    bell()
                }
                Action::Cycle => self.cycle(),
                Action::Float | Action::Stack { .. } | Action::Move(_)
                    if !self.editing || !self.floating =>
                {
                    bell()
                }
                Action::Float => self.float(),
                Action::Stack { top } => match self.float_of(focus) {
                    Some(_) => {
                        self.request(|req| Message::StackFloat {
                            req,
                            block: focus,
                            top,
                        });
                    }
                    None => bell(),
                },
                Action::Move(dir) => self.nudge(floats::moved, dir),
                Action::Resize(dir) if self.float_of(focus).is_some() => {
                    self.nudge(floats::resized, dir)
                }
                Action::Resize(dir) => self.resize(dir),
                Action::Swap { next } => self.swap(next),
                Action::DetachBlock => {
                    self.request(|req| Message::DetachBlock { req, block: focus });
                }
                Action::Unknown => bell(),
            }
        }

        /// Scrolls the focused block to the next or previous prompt; rings
        /// when there is none or the block is a full-screen program's.
        fn prompt(&mut self, next: bool) {
            let focus = self.focus;
            let moved = self
                .panes
                .get_mut(&focus)
                .and_then(|pane| pane.term.as_mut())
                .is_some_and(|(grid, _)| match next {
                    true => grid.scroll_to_next_prompt(),
                    false => grid.scroll_to_prev_prompt(),
                });
            if !moved {
                return bell();
            }
            self.browsing = self.grid(focus).is_some_and(|grid| grid.view_offset > 0);
            self.sync();
            self.draw();
        }

        /// Opens the pairing overlay over the focused block (C57). It makes
        /// a token with ctl on this host, so it needs no lease and no call.
        fn pair(&mut self) {
            if self.pairing.is_some() || !self.shows(self.focus) {
                return bell();
            }
            let settings = Settings::from_env(self.pair_env);
            self.pairing = Some(Pair::open(&settings));
            self.browsing = true;
            self.sync();
            self.draw();
        }

        /// Takes keyboard `bytes` for the pairing overlay; a confirmed
        /// principal makes the token, which the overlay then shows once.
        fn paired(&mut self, bytes: &[u8]) {
            let (cols, rows) = self
                .visible()
                .iter()
                .find(|(block, _)| *block == self.focus)
                .map_or((0, 0), |(_, r)| {
                    (usize::from(r.size.cols()), usize::from(r.size.rows()))
                });
            let Some(pair) = self.pairing.as_mut() else {
                return self.live();
            };
            match pair.keys(bytes, cols, rows) {
                PairStep::Leave => self.live(),
                PairStep::Open => self.draw(),
                PairStep::Mint(principal) => {
                    let made = Settings::from_env(self.pair_env)
                        .and_then(|settings| settings.mint(&principal));
                    if let Some(pair) = self.pairing.as_mut() {
                        pair.made(made);
                    }
                    self.draw();
                }
            }
        }

        /// Opens find on the focused block, over its history.
        fn find(&mut self) {
            if self.grid(self.focus).is_none() {
                return bell();
            }
            self.finding = Some(Find::default());
            self.browsing = true;
            self.sync();
            self.draw();
        }

        /// Takes keyboard `bytes` for the open find bar.
        fn found(&mut self, bytes: &[u8]) {
            let focus = self.focus;
            let Some((find, grid)) = self.finding.as_mut().zip(
                self.panes
                    .get_mut(&focus)
                    .and_then(|pane| pane.term.as_mut())
                    .map(|(grid, _)| grid),
            ) else {
                return self.live();
            };
            match find.keys(grid, bytes) {
                Step::Leave => self.live(),
                Step::Open => self.draw(),
            }
        }

        /// Starts the focused block's ended command again (D338): it needs
        /// the call and the lease, and the server refuses a block still
        /// running, which shows why. An agent's block asks first (card
        /// #1635): its run is paid and one key would start it.
        fn rerun(&mut self) {
            let block = self.focus;
            let ready = self
                .panes
                .get(&block)
                .is_some_and(|p| p.rerun && p.leased && p.rerunning.is_none());
            if !ready {
                return bell();
            }
            let Some(who) = self.agents.get(&block) else {
                return self.send_rerun(block);
            };
            self.show_rerun_line(RerunLine::ask(block, who));
        }

        /// Sends `terminal.rerun` for `block`, as the gate allowed.
        fn send_rerun(&mut self, block: BlockId) {
            let Some(pane) = self.panes.get_mut(&block) else {
                return bell();
            };
            pane.rerunning = Some(pane.send(|req| Message::BlockCall {
                req,
                block,
                method: "terminal.rerun".into(),
                args: Vec::new(),
            }));
        }

        fn show_rerun_line(&mut self, line: RerunLine) {
            self.rerun_line = Some(line);
            self.browsing = true;
            self.sync();
            self.draw();
        }

        /// Takes the keyboard `bytes` that answer the re-run line: `y` to its
        /// question starts the run; anything else only ends the line.
        fn rerun_answered(&mut self, bytes: &[u8]) {
            let line = self.rerun_line.take();
            self.live();
            if let Some(line) = line.filter(|l| l.asking && matches!(bytes, b"y" | b"Y")) {
                self.send_rerun(line.block);
            }
        }

        /// Opens the workspace tree over the focused block: it asks for the
        /// block's workspace, so it needs the server's call and the lease.
        fn explore(&mut self) {
            let block = self.focus;
            let Some((status, attributed)) = self
                .panes
                .get(&block)
                .filter(|p| p.workspace && p.leased)
                .map(|p| (p.status, p.status && p.attributed))
            else {
                return bell();
            };
            if self.exploring.is_some() {
                return bell();
            }
            self.exploring = Some(Exploring {
                block,
                explorer: Explorer::opened(status).attributing(attributed),
                req: None,
                touched_req: None,
                by_ask: false,
                stat_req: None,
                origin: block,
                lease_wait: false,
                view_only: false,
                cd: None,
            });
            self.list_workspace(None);
            self.browsing = true;
            self.sync();
            self.draw();
        }

        /// Asks to list `path` of the tree's block's workspace, on the
        /// block's own connection, which holds the lease; the reply reaches
        /// [`App::on_pane`].
        fn list_workspace(&mut self, path: Option<String>) {
            let args = path.map(|p| ("path".into(), Value::Text(p)));
            let req = self.workspace_call("terminal.workspace-list", args.into_iter().collect());
            let Some(open) = self.exploring.as_mut() else {
                return;
            };
            open.req = req;
            if req.is_none() {
                open.explorer.refuse(if open.view_only {
                    "this block is not leased for listing"
                } else {
                    "the server has not answered earlier listings"
                });
            }
        }

        /// Sends `method` for the open tree's block and remembers its
        /// request, to know its refusal from the lease's. `None` at
        /// [`LISTINGS`] unanswered: none is forgotten, so no more is asked.
        fn workspace_call(&mut self, method: &str, args: Vec<(String, Value)>) -> Option<u64> {
            let open = self.exploring.as_ref()?;
            let (block, peer) = (open.block, open.view_only);
            let pane = self.panes.get_mut(&block)?;
            // A peer is read only under the lease it took for listing (D380).
            if pane.listings.len() >= LISTINGS || (peer && !pane.leased) {
                return None;
            }
            let req = pane.send(|req| Message::BlockCall {
                req,
                block,
                method: method.into(),
                args,
            });
            pane.listings.push(req);
            Some(req)
        }

        /// Makes the calls the open tree wants besides listings.
        fn ask_workspace(&mut self) {
            // A peer is listing-only (D380): no change marks, no stat.
            if self.exploring.as_ref().is_some_and(|o| o.view_only) {
                return;
            }
            while let Some(ask) = self.exploring.as_mut().and_then(|o| o.explorer.wants()) {
                let (method, args) = match &ask {
                    Call::Touched => ("terminal.workspace-touched", Vec::new()),
                    Call::TouchedBy => ("terminal.workspace-touched-by", Vec::new()),
                    Call::Stat(p) => (
                        "terminal.workspace-stat",
                        vec![("path".to_owned(), Value::Text(p.clone()))],
                    ),
                };
                let req = self.workspace_call(method, args);
                let Some(open) = self.exploring.as_mut() else {
                    return;
                };
                match ask {
                    Call::Touched | Call::TouchedBy => {
                        open.touched_req = req;
                        open.by_ask = matches!(ask, Call::TouchedBy);
                    }
                    Call::Stat(_) => {
                        open.stat_req = req;
                        // Unsent at the bound: a plain miss, not asked again.
                        if req.is_none() {
                            open.explorer.load_stat(None);
                        }
                    }
                }
            }
        }

        /// Moves the tree to the next (or previous) block of the same card
        /// that is shown here (D379): the focus goes there, so the lease the
        /// listing needs is taken the way a focused block's is, and given
        /// back when the focus leaves (D380). The card is the launcher's own
        /// label; it groups blocks the session holds and reaches no path.
        fn card_peer(&mut self, forward: bool) {
            let Some((from, origin)) = self.exploring.as_ref().map(|o| (o.block, o.origin)) else {
                return;
            };
            let Some(card) = self.cards.get(&from) else {
                if let Some(open) = self.exploring.as_mut() {
                    open.explorer.say("this block has no card");
                }
                return self.draw();
            };
            let shown: Vec<BlockId> = self
                .visible()
                .into_iter()
                .map(|(b, _)| b)
                .filter(|b| self.cards.get(b) == Some(card))
                .filter(|b| self.panes.get(b).is_some_and(|p| p.workspace))
                .collect();
            let at = shown.iter().position(|b| *b == from).unwrap_or(0);
            let step = if forward {
                1
            } else {
                shown.len().saturating_sub(1)
            };
            let peer = shown.get((at + step) % shown.len().max(1)).copied();
            let Some(peer) = peer.filter(|p| *p != from) else {
                if let Some(open) = self.exploring.as_mut() {
                    open.explorer
                        .say("no other block of this card is shown here");
                }
                return self.draw();
            };
            // Back on the origin the tree is the origin's own, with its status
            // and actions; any other block is read for listing only.
            let view_only = peer != origin;
            let status = !view_only && self.panes.get(&peer).is_some_and(|p| p.status);
            let attribute = status && self.panes.get(&peer).is_some_and(|p| p.attributed);
            self.exploring = Some(Exploring {
                block: peer,
                explorer: Explorer::opened(status).attributing(attribute),
                req: None,
                touched_req: None,
                by_ask: false,
                stat_req: None,
                origin,
                lease_wait: true,
                view_only,
                cd: None,
            });
            self.focus_on(peer);
            self.sync();
            self.start_listing();
            self.draw();
        }

        /// Lists the open tree's root once its block's lease is held; until
        /// then the lease is waited for (it is asked when the focus moves).
        fn start_listing(&mut self) {
            let Some(open) = self.exploring.as_mut() else {
                return;
            };
            let leased = self.panes.get(&open.block).is_some_and(|p| p.leased);
            if !leased {
                open.explorer.say("taking the lease to read this block...");
                return;
            }
            open.lease_wait = false;
            open.explorer.clear_note();
            self.list_workspace(None);
            self.ask_workspace();
        }

        /// Opens `file` of the tree in an editor, in a new block that starts in
        /// the tree's block's own workspace (D378). The request goes on that
        /// block's connection, which holds the lease the server asks for. This
        /// says where the new block starts, not that its editor opens that very
        /// file: the file is named relative to it and resolved there.
        fn edit(&mut self, file: String) {
            let Some(open) = self.exploring.as_mut() else {
                return;
            };
            let block = open.block;
            let Some(program) = explorer::edit_program(&file) else {
                open.explorer.say("open refused: unsafe name");
                return self.draw();
            };
            let pane = self
                .panes
                .get_mut(&block)
                .filter(|p| p.opening && p.leased && p.opened_req.is_none());
            let Some((window, pane)) = self.window.zip(pane) else {
                open.explorer
                    .say("open needs a server that starts blocks in a workspace");
                return self.draw();
            };
            let size = pane
                .size()
                .unwrap_or_else(|| Size::new(80, 24).expect("size"));
            let req = pane.send(|req| Message::CreateBlock {
                req,
                window,
                size,
                launch: Launch {
                    program: Some(program),
                    workspace_of: Some(block),
                    ..Launch::default()
                },
            });
            pane.opened_req = Some(req);
            // The tree stays up until the block exists, so a refusal has
            // somewhere to be said.
            open.explorer.say("opening in the editor...");
            self.draw();
        }

        /// Takes keyboard `bytes` for the open workspace tree.
        fn explored(&mut self, bytes: &[u8]) {
            let Some(open) = self.exploring.as_mut() else {
                return;
            };
            // A `cd` asked for waits on one key: `y` types it, any other
            // cancels and is not acted on.
            if let Some((_, line)) = open.cd.take() {
                if bytes == b"y" {
                    let block = open.block;
                    if let Some(pane) = self.panes.get_mut(&block) {
                        pane.typed(line);
                    }
                    return self.live();
                }
                open.explorer.say("cd cancelled");
                return self.draw();
            }
            match explorer::press(&mut open.explorer, bytes) {
                Explored::Leave => self.live(),
                Explored::Edit(_) | Explored::Cd(_) if open.view_only => {
                    open.explorer
                        .say("view only: this block is leased for listing; go back to act");
                    self.draw();
                }
                Explored::Edit(file) => self.edit(file),
                Explored::Card(forward) => self.card_peer(forward),
                Explored::Cd(dir) => {
                    match explorer::cd_command(&dir) {
                        Some(line) => {
                            open.explorer
                                .say(&format!("type `cd -- '{dir}'` in the shell? y = yes"));
                            open.cd = Some((dir, line));
                        }
                        None => open.explorer.say("cd refused: unsafe name"),
                    }
                    self.draw();
                }
                Explored::Open => {
                    self.ask_workspace();
                    self.draw();
                }
                Explored::Fetch(path) => {
                    self.list_workspace(Some(path));
                    self.ask_workspace();
                    self.draw();
                }
                Explored::Copy(path) => {
                    // Asked for by a key; the terminal may ignore OSC 52, so
                    // the note says what was sent, not that it landed.
                    let seq = osc52_set(&path);
                    // A write that fails ends the client, as every other
                    // terminal write does; only the size is the note's.
                    if let Some(seq) = &seq {
                        write(seq.as_bytes(), &mut self.ended);
                    }
                    if let Some(open) = self.exploring.as_mut() {
                        open.explorer.say(if seq.is_some() {
                            "path sent to the clipboard (needs OSC 52)"
                        } else {
                            "path not copied: too long"
                        });
                    }
                    self.draw();
                }
            }
        }

        /// Gives the tree the answer to the request `req`, if it is one of
        /// its own: the listing, the change marks or the cursor row's stat.
        fn listed_workspace(&mut self, block: BlockId, req: u64, answer: Result<&str, &str>) {
            let Some(open) = self.exploring.as_mut().filter(|o| o.block == block) else {
                return;
            };
            // A reply may replace the notice that asked for a `cd`'s yes, so
            // the question is dropped with it: a `y` must never type what the
            // screen no longer asks.
            if [open.req, open.touched_req, open.stat_req].contains(&Some(req))
                && open.cd.take().is_some()
            {
                // Its question goes too, before the reply may set a note.
                open.explorer.clear_note();
            }
            if open.req == Some(req) {
                open.req = None;
                match answer {
                    Ok(text) => open.explorer.load(text),
                    Err(why) => open.explorer.refuse(why),
                }
            } else if open.touched_req == Some(req) {
                open.touched_req = None;
                // Refused where there is no git, or on an agent's block:
                // the tree is unmarked, unless attribution is on, which asks
                // `-touched-by` once; its own refusal is a plain miss.
                match (answer, open.by_ask) {
                    (Ok(text), false) => open.explorer.load_touched(text),
                    (Ok(text), true) => open.explorer.load_touched_by(text),
                    (Err(_), false) => open.explorer.touched_refused(),
                    (Err(_), true) => {}
                }
            } else if open.stat_req == Some(req) {
                open.stat_req = None;
                open.explorer.load_stat(answer.ok());
            } else {
                return;
            }
            self.ask_workspace();
            self.draw();
        }

        /// Back to the live screen after browsing history.
        fn live(&mut self) {
            self.browsing = false;
            self.finding = None;
            self.pairing = None;
            self.rerun_line = None;
            // A tree moved to another block of its card gives the focus back.
            let origin = self.exploring.take().map(|o| o.origin);
            if let Some(origin) = origin.filter(|o| *o != self.focus && self.panes.contains_key(o))
            {
                self.focus_on(origin);
            }
            for pane in self.panes.values_mut() {
                if let Some((grid, _)) = pane.term.as_mut() {
                    grid.reset_view();
                }
            }
            self.sync();
            self.draw();
        }

        /// Whether `block` is in the layout shown, or floats over it.
        fn shows(&self, block: BlockId) -> bool {
            self.float_of(block).is_some()
                || self
                    .layout
                    .as_ref()
                    .is_some_and(|l| l.blocks().contains(&block))
        }

        /// Focuses `block` here at once and, on a server that keeps the
        /// focus, there too (see [`Follow`]).
        fn focus_on(&mut self, block: BlockId) {
            self.focus = block;
            if !self.focusing || self.window.is_none() {
                return;
            }
            let req = self.request(|req| Message::FocusBlock { req, block });
            // 0: not sent, the path being down.
            if req != 0 {
                self.follow.asked(req);
            }
        }

        /// Takes the server's focus: at once, or with a layout change held
        /// back, once it is applied.
        fn take_focus(&mut self, focus: Option<BlockId>) {
            let Some(block) = focus else {
                return;
            };
            match self.pending.as_mut() {
                Some(pending) => pending.focus = Some(block),
                None if block != self.focus => {
                    self.focus = block;
                    self.sync();
                }
                None => {}
            }
        }

        /// The block shown after `from`, wrapping; `None` when it is the
        /// only one.
        fn next_shown(&self, from: BlockId) -> Option<BlockId> {
            let shown = self.visible();
            let at = shown.iter().position(|(b, _)| *b == from);
            let (next, _) = shown.get(at.map_or(0, |i| (i + 1) % shown.len()))?;
            (*next != from).then_some(*next)
        }

        /// Focuses the next block shown, wrapping.
        fn cycle(&mut self) {
            match self.next_shown(self.focus) {
                Some(block) => self.focus_on(block),
                None => bell(),
            }
            self.sync();
        }

        /// The place of `block` if it floats.
        fn float_of(&self, block: BlockId) -> Option<FloatRect> {
            self.floats.iter().find(|f| f.block == block).map(|f| f.at)
        }

        /// Floats the focused block, if it is a tile.
        fn float(&mut self) {
            let block = self.focus;
            match (self.float_of(block), floats::first()) {
                (None, Some(at)) => {
                    self.request(|req| Message::PlaceFloat { req, block, at });
                }
                _ => bell(),
            }
        }

        /// Asks for the focused float to be `edit`ed one step toward `dir`;
        /// rings when it is no float or at its limit.
        fn nudge(&mut self, edit: fn(FloatRect, Dir) -> Option<FloatRect>, dir: Dir) {
            let block = self.focus;
            match self.float_of(block).and_then(|at| edit(at, dir)) {
                Some(at) => {
                    self.request(|req| Message::PlaceFloat { req, block, at });
                }
                None => bell(),
            }
        }

        /// Asks for the focused block's share of its split along `dir`'s
        /// axis to grow (right, down) or shrink (left, up) by [`STEP`]
        /// points.
        fn resize(&mut self, dir: Dir) {
            let block = self.focus;
            let (axis, grow) = match dir {
                Dir::Left => (Axis::Columns, false),
                Dir::Right => (Axis::Columns, true),
                Dir::Up => (Axis::Rows, false),
                Dir::Down => (Axis::Rows, true),
            };
            let Some(now) = self.layout.as_ref().and_then(|l| l.share_of(block, axis)) else {
                return bell();
            };
            let percent = match grow {
                true => now.percent().saturating_add(STEP),
                false => now.percent().saturating_sub(STEP),
            };
            match Share::new(percent.clamp(1, 99)) {
                Some(share) if share != now => {
                    self.request(|req| Message::ResizeSplit {
                        req,
                        block,
                        axis,
                        share,
                    });
                }
                _ => bell(),
            }
        }

        /// Asks for the focused block to trade places with the next or
        /// previous block in layout order; the focus goes with it.
        fn swap(&mut self, next: bool) {
            let block = self.focus;
            let toward = if next { Toward::Next } else { Toward::Previous };
            let other = self
                .layout
                .as_ref()
                .and_then(|l| l.neighbour(block, toward));
            match other {
                Some(other) => {
                    self.request(|req| Message::SwapBlocks { req, block, other });
                }
                None => bell(),
            }
        }

        /// Tells the server the actions another client may ask this one to
        /// run (C44).
        fn tell_actions(&mut self) {
            if !self.acting {
                return;
            }
            let actions = actions::NAMES.iter().map(|n| (*n).to_owned()).collect();
            self.request(|req| Message::SetActions { req, actions });
        }

        fn on_control(&mut self, message: Message) {
            match message {
                Message::Event { event, .. } => self.on_event(event),
                // A same-account client asked for an action (C44). A name
                // this client never told means nothing: it is dropped. It
                // goes through `typed`, so it waits behind a takeover and a
                // detach as a key does.
                Message::ActionRun { action, .. } if self.acting => {
                    if let Some(action) = actions::named(&action) {
                        self.typed(action);
                    }
                }
                Message::Done {
                    req,
                    created: Some(id),
                } if self.split == Some(req) => {
                    self.split = None;
                    self.arriving = Some(BlockId::from_uuid(id));
                    self.sync();
                }
                Message::Datagram { req, port, id, key } if self.asked(req) => {
                    self.offered(Some(Onto::Offer(port, id, key.0)))
                }
                Message::Failed { req, .. } if self.asked(req) => self.offered(None),
                Message::Done { req, .. } if self.follow.owns(req) => self.follow.done(req),
                // A focus request refused (the block left meanwhile) needs
                // no bell: the server's focus is taken all the same.
                Message::Failed { req, .. } if self.follow.owns(req) => {
                    let focus = self.follow.refused(req);
                    self.take_focus(focus.flatten());
                }
                Message::Entry { req, .. } if self.listing(req) => {
                    if let Some(listing) = self.listing.as_mut() {
                        listing.entries.push(message);
                    }
                }
                Message::Done { req, .. } if self.listing(req) => self.listed(),
                Message::Failed { req, .. } if self.listing(req) => {
                    self.listing = None;
                    self.list_wanted();
                }
                Message::Failed { .. } => bell(),
                _ => {}
            }
        }

        fn on_event(&mut self, event: Event) {
            match event {
                Event::LayoutChanged {
                    window,
                    layout,
                    zoomed,
                } if Some(window) == self.window => self.relayout(layout, zoomed),
                Event::FloatsChanged { window, floats } if Some(window) == self.window => {
                    self.refloat(floats)
                }
                Event::WindowClosed { window } if Some(window) == self.window => {
                    self.gone = true;
                    self.relayout(None, None);
                    // The window's floats close with it; no event says so.
                    self.refloat(Vec::new());
                }
                Event::FocusChanged { window, block } if Some(window) == self.window => {
                    let focus = self.follow.told(block);
                    self.take_focus(focus.flatten());
                }
                // The session's active window moved to another: show it.
                Event::ActiveWindowChanged {
                    session,
                    window: Some(window),
                } if self.session == Some(session) && Some(window) != self.heading() => {
                    self.list(Why::Show(window))
                }
                // A block detached from the empty layout may have closed.
                Event::BlockClosed { .. } if self.layouts && self.layout.is_none() => {
                    self.list(Why::Blocks)
                }
                // Without layouts the only block shown is the first.
                Event::BlockClosed { block }
                    if !self.layouts && self.layout == Some(Layout::Block(block)) =>
                {
                    self.relayout(None, None)
                }
                _ => {}
            }
        }

        fn on_pane(&mut self, tag: Tag, message: Message) {
            if !self.current(tag) {
                return;
            }
            let block = tag.0;
            if let Message::Done { req, .. } = &message {
                self.synced(Some((block, *req)));
            }
            let Some(pane) = self.panes.get_mut(&block) else {
                return;
            };
            match pane.take(block, message) {
                Ok(Change::None) => {}
                Ok(Change::Ready) => {
                    if self.shown == Shown::Passing(block) {
                        let painted = self.panes.get(&block).and_then(|p| p.term.as_ref());
                        if let Some((grid, _)) = painted {
                            write(&pass(grid), &mut self.ended);
                            self.passed = None;
                        }
                    }
                    self.fit();
                }
                Ok(Change::Output(data)) => {
                    if self.shown == Shown::Passing(block) {
                        // Put back what predictions cover first, so the
                        // output lands on the screen it was written for.
                        let erased = self.passed.take().map(|p| p.erase());
                        let bytes = self.no_win32.filter(&data);
                        write(
                            &[erased.unwrap_or_default(), bytes].concat(),
                            &mut self.ended,
                        );
                    }
                }
                // The focus may have moved on while the lease was asked for.
                Ok(Change::Leased) => {
                    self.lease();
                    self.fit();
                    if self
                        .exploring
                        .as_ref()
                        .is_some_and(|o| o.block == block && o.lease_wait)
                    {
                        self.start_listing();
                        self.draw();
                    }
                }
                // Held by another client: said in the tree, never taken over.
                Ok(Change::LeaseRefused(why)) => {
                    if let Some(open) = self.exploring.as_mut().filter(|o| o.block == block) {
                        open.lease_wait = false;
                        open.explorer.refuse(&format!("leased elsewhere: {why}"));
                        self.draw();
                    }
                }
                Ok(Change::Closed) => {
                    pane.closed = true;
                    self.on_event(Event::BlockClosed { block });
                    let leaving = self
                        .pending
                        .as_ref()
                        .is_some_and(|p| p.leaving.contains(&block));
                    if leaving {
                        self.drained(block);
                    }
                }
                // Only the block asked for is worth stopping over; any
                // other is closing, and the layout will drop it.
                Ok(Change::Refused(reason)) if self.panes.len() == 1 => {
                    self.end(Ended::Failed(reason))
                }
                Ok(Change::Refused(_)) => {}
                Ok(Change::Listed(req, answer)) => {
                    let answer = answer.as_ref().map(String::as_str).map_err(String::as_str);
                    self.listed_workspace(block, req, answer);
                }
                Ok(Change::Reran(Err(reason))) => {
                    self.show_rerun_line(RerunLine::refused(block, &reason));
                }
                Ok(Change::Reran(Ok(()))) => {}
                Ok(Change::Started(id)) => {
                    if self.exploring.as_ref().is_some_and(|o| o.block == block) {
                        self.exploring = None;
                    }
                    // A zoom stays over a new block: leave it, or the editor
                    // would start hidden and the keys go on to the old pane.
                    if let (Some(_), Some(window)) = (self.zoomed, self.window) {
                        self.request(|req| Message::Unzoom { req, window });
                    }
                    self.arriving = Some(id);
                    self.sync();
                }
                Ok(Change::StartRefused(why)) => {
                    if let Some(open) = self.exploring.as_mut().filter(|o| o.block == block) {
                        open.explorer.say(&format!("open refused: {why}"));
                        self.draw();
                    } else {
                        bell();
                    }
                }
                // The tree reads the block's workspace by its lease.
                Ok(Change::Unleased) => {
                    if self.exploring.as_ref().is_some_and(|o| o.block == block) {
                        self.live();
                    }
                }
                Err(why) => self.end(Ended::Failed(why)),
            }
        }

        /// The blocks shown and where: the zoomed block over everything,
        /// else every block with room in the layout, then the floats over
        /// them, back to front.
        fn visible(&self) -> Vec<(BlockId, Rect)> {
            let whole = Rect {
                x: 0,
                y: 0,
                size: self.area,
            };
            let tiles = match (&self.layout, self.zoomed) {
                (Some(layout), Some(block)) if layout.blocks().contains(&block) => {
                    return vec![(block, whole)];
                }
                (Some(layout), _) => layout.rects(self.area),
                (None, _) => Vec::new(),
            };
            let floats = self
                .floats
                .iter()
                .filter_map(|f| Some((f.block, screen::float_inner(f.at, self.area)?)));
            tiles.into_iter().chain(floats).collect()
        }

        /// Brings connections, leases and the screen in line with the
        /// layout, the zoom, the focus and the terminal's size.
        fn sync(&mut self) {
            // The path is down: nothing to open, lease or show until it is
            // back, when this runs again.
            if self.lost.is_some() {
                return;
            }
            let visible = self.visible();
            // A window whose blocks are all detached from its layout shows
            // nothing until one is moved back; a closed one ends the client.
            let empty_window = self.layouts && self.inspect && self.window.is_some() && !self.gone;
            if visible.is_empty() && !empty_window && self.floats.is_empty() {
                self.end(Ended::Closed);
                return;
            }
            let shows = |block: BlockId| visible.iter().any(|(b, _)| *b == block);
            if let Some(block) = self.arriving.filter(|b| shows(*b)) {
                self.arriving = None;
                self.focus_on(block);
            }
            if let Some(&(first, _)) = visible.first()
                && !shows(self.focus)
            {
                self.focus = first;
            }
            let gone: Vec<BlockId> = self.panes.keys().filter(|b| !shows(**b)).copied().collect();
            // Left on purpose, so detached first: a server keeps a client
            // whose connection just ends, lease and all, for a reconnect,
            // and the block's next client could not lease it meanwhile.
            for block in gone {
                if let Some(mut pane) = self.panes.remove(&block) {
                    pane.send(|req| Message::Detach { req });
                    pane.hang_up();
                }
            }
            for (block, _) in &visible {
                if !self.panes.contains_key(block) {
                    match self.open(*block) {
                        Ok(pane) => {
                            self.panes.insert(*block, pane);
                        }
                        Err(ended) => {
                            self.end(ended);
                            return;
                        }
                    }
                }
            }
            self.lease();
            self.fit();
            // Browsing ends when the focused block is back on its live screen
            // (it closed, or the server changed the focus).
            // The workspace tree belongs to the block it opened over.
            if self
                .exploring
                .as_ref()
                .is_some_and(|o| o.block != self.focus)
            {
                self.exploring = None;
            }
            self.browsing = self.exploring.is_some()
                || self.pairing.is_some()
                || self.rerun_line.is_some()
                || (self.browsing && self.grid(self.focus).is_some_and(|g| g.view_offset > 0));
            let shown = match visible.as_slice() {
                [(only, _)] if !self.browsing && self.float_of(*only).is_none() => {
                    Shown::Passing(*only)
                }
                _ => Shown::Composed(None),
            };
            if shown != self.shown || matches!(shown, Shown::Composed(_)) {
                self.show(shown);
            }
        }

        /// Holds the focused block's input lease and no other, so other
        /// clients and agents may type into the blocks not in focus.
        fn lease(&mut self) {
            let focus = self.focus;
            // The block a card tree was opened over keeps the lease it held
            // while the tree reads a peer (D380 (5)); a peer's is given back.
            let keep = self
                .exploring
                .as_ref()
                .filter(|o| o.view_only)
                .map(|o| o.origin);
            for (block, pane) in &mut self.panes {
                match *block == focus {
                    true if !pane.leased && pane.asking.is_none() => {
                        let block = *block;
                        pane.asking = Some(pane.send(|req| Message::AcquireLease { req, block }));
                        pane.retained = false;
                    }
                    false if Some(*block) == keep => {}
                    // The server refuses a release of a lease that is not
                    // this client's, so another holder keeps it.
                    false if pane.leased || pane.retained => {
                        let block = *block;
                        pane.send(|req| Message::ReleaseLease { req, block });
                        pane.leased = false;
                        pane.retained = false;
                        pane.unpredict();
                    }
                    _ => {}
                }
            }
        }

        /// Resizes the focused block to its place, if it holds the lease
        /// and is a different size.
        fn fit(&mut self) {
            let focus = self.focus;
            // A peer is read under a lease for listing: it is not resized.
            if self
                .exploring
                .as_ref()
                .is_some_and(|o| o.view_only && o.block == focus)
            {
                return;
            }
            let Some((_, rect)) = self.visible().into_iter().find(|(b, _)| *b == focus) else {
                return;
            };
            let Some(pane) = self.panes.get_mut(&focus) else {
                return;
            };
            let size = rect.size;
            if pane.leased && pane.sizing != Some(size) && pane.size().is_some_and(|s| s != size) {
                pane.sizing = Some(size);
                pane.send(|req| Message::Resize {
                    req,
                    block: focus,
                    size,
                });
            }
        }

        /// Connects to the server for `block` and attaches to it; the
        /// Welcome is due within [`HANDSHAKE`].
        fn open(&mut self, block: BlockId) -> Result<Pane, Ended> {
            let by = Instant::now() + HANDSHAKE;
            match reach(&self.socket, block, None, by, &NEVER) {
                Ok(opened) => Ok(self.pane(opened)),
                Err(Missed::Retry(why) | Missed::Broken(why, _)) => Err(Ended::Failed(why)),
                Err(Missed::Dropped) => Err(Ended::Dropped),
            }
        }

        /// Listens to a block's connection. One that continues a client is
        /// still attached as it was, and the server sends the screen again;
        /// any other attaches. Either asks for the lease when in focus.
        fn pane(&mut self, opened: Opened) -> Pane {
            let block = opened.block;
            self.opened += 1;
            let tag = (block, self.opened);
            let tx = self.tx.clone();
            let conn = opened.conn;
            let reader = std::thread::spawn(move || {
                read(
                    conn,
                    &tx,
                    move |message| Input::Pane(tag, message),
                    Input::PaneEnded(tag),
                )
            });
            let mut pane = Pane {
                generation: tag.1,
                block,
                takeover: opened.takeover,
                closed: false,
                conn: opened.writer,
                stream: opened.stream,
                next: 1,
                attach: 0,
                receiver: Some(Receiver::default()),
                term: None,
                asking: None,
                waiting: Vec::new(),
                // Asked for again even on a takeover: silence may have
                // released the lease meanwhile (UDP-TRANSPORT.md).
                leased: false,
                retained: opened.resumed.is_some(),
                sizing: None,
                reader: Some(reader),
                predict: (self.predicting && opened.features.contains(PREDICT))
                    .then(Predictor::default),
                gate: Gate::default(),
                workspace: opened
                    .features
                    .contains(Features::BLOCK_CALL.union(Features::WORKSPACE)),
                status: opened.features.contains(Features::WORKSPACE_STATUS),
                attributed: attribution_on()
                    && opened.features.contains(Features::WORKSPACE_ATTRIBUTION),
                rerun: opened
                    .features
                    .contains(Features::BLOCK_CALL.union(Features::HOLD)),
                rerunning: None,
                opening: opened
                    .features
                    .contains(Features::LAUNCH.union(Features::LAUNCH_IN_WORKSPACE)),
                opened_req: None,
                listings: Vec::new(),
            };
            if opened.resumed.is_none() {
                pane.attach = pane.send(|req| Message::Attach { req, block });
            }
            pane
        }

        /// Switches what the terminal shows: one block's own output, or
        /// several composed on the alternate screen.
        fn show(&mut self, shown: Shown) {
            if matches!(shown, Shown::Passing(_)) {
                // A new stream: what was held belongs to the last one.
                self.no_win32 = NoWin32Input::default();
            }
            let bytes = self.handover(&shown);
            write(&bytes, &mut self.ended);
            #[cfg(test)]
            {
                self.handed = bytes.clone();
            }
            self.coloured = match &shown {
                Shown::Passing(_) => true,
                // RESTORE put the terminal's own colour back.
                Shown::Composed(_) if bytes.is_empty() => self.coloured,
                Shown::Composed(_) => false,
                Shown::Nothing => self.coloured,
            };
            self.mirrored = None;
            self.passed = None;
            self.shown = shown;
        }

        /// The bytes that hand the terminal from what it shows to `shown`.
        /// Whatever colour the last view may have given the cursor is put
        /// back first, so the next starts from the terminal's own, as
        /// [`pass`] and a first [`screen::render`] take it to.
        fn handover(&self, shown: &Shown) -> Vec<u8> {
            match shown {
                // A block not ready yet is passed on Ready.
                Shown::Passing(block) => {
                    let uncolour = match self.coloured {
                        true => screen::cursor_colour(None).into_bytes(),
                        false => Vec::new(),
                    };
                    let passed = match self.panes.get(block).and_then(|p| p.term.as_ref()) {
                        Some((grid, _)) => pass(grid),
                        None => b"\x1b[?1049l".to_vec(),
                    };
                    [uncolour, passed].concat()
                }
                Shown::Composed(_) => match self.shown {
                    Shown::Composed(_) => Vec::new(),
                    // Undo the modes and cursor colour the passed-through
                    // program set, then draw where the shell's screen is kept.
                    _ => [RESTORE, b"\x1b[?1049h"].concat(),
                },
                Shown::Nothing => Vec::new(),
            }
        }

        /// What `block` shows: from its connection, or while the path is
        /// down, what it last showed on the lost one.
        fn grid(&self, block: BlockId) -> Option<&Grid> {
            let lost = self.abandoned.iter().flat_map(|a| &a.panes);
            let mut panes = self.panes.get(&block).into_iter().chain(lost);
            let pane = panes.find(|p| p.block == block)?;
            pane.term.as_ref().map(|(grid, _)| grid)
        }

        /// The open workspace tree, drawn over the focused block.
        fn paint_explorer(&self, frame: &mut Frame, visible: &[(BlockId, Rect)]) {
            let Some(Exploring { explorer, .. }) = &self.exploring else {
                return;
            };
            let Some((_, rect)) = visible.iter().find(|(block, _)| *block == self.focus) else {
                return;
            };
            let (cols, rows) = (usize::from(rect.size.cols()), usize::from(rect.size.rows()));
            frame.panel(*rect, &explorer::render(explorer, cols, rows));
        }

        /// The open pairing overlay, drawn over the focused block.
        fn paint_pair(&self, frame: &mut Frame, visible: &[(BlockId, Rect)]) {
            let Some(pair) = &self.pairing else {
                return;
            };
            let Some((_, rect)) = visible.iter().find(|(block, _)| *block == self.focus) else {
                return;
            };
            let (cols, rows) = (usize::from(rect.size.cols()), usize::from(rect.size.rows()));
            frame.panel(*rect, &pair::render(pair, cols, rows));
        }

        /// The open find bar's matches and prompt, drawn onto `frame`.
        fn paint_find(&self, frame: &mut Frame, visible: &[(BlockId, Rect)]) {
            let (Some(find), Some(grid)) = (&self.finding, self.grid(self.focus)) else {
                return;
            };
            let Some((_, rect)) = visible.iter().find(|(block, _)| *block == self.focus) else {
                return;
            };
            let top = grid.scrollback_len().saturating_sub(grid.view_offset);
            let active = find.active();
            for hit in find.hits() {
                if let Some(row) = hit.abs.checked_sub(top) {
                    frame.mark(*rect, (hit.col, row), hit.len, Some(*hit) == active);
                }
            }
            let place = match find.position() {
                Some((at, of)) => format!("  {at}/{of}"),
                None if find.query().is_empty() => String::new(),
                None => "  no matches".to_string(),
            };
            frame.bar(*rect, &format!("/{}{place}", find.query()));
        }

        /// The re-run line, on the bottom row of the block it is about.
        fn paint_rerun_line(&self, frame: &mut Frame, visible: &[(BlockId, Rect)]) {
            let Some(line) = &self.rerun_line else {
                return;
            };
            if let Some((_, rect)) = visible.iter().find(|(block, _)| *block == line.block) {
                frame.bar(*rect, &line.text);
            }
        }

        /// The predictions to draw over `block`: the focused block's, on a
        /// slow path.
        fn overlay(&self, block: BlockId) -> Option<Overlay> {
            let pane = self.panes.get(&block).filter(|_| block == self.focus)?;
            pane.predict
                .as_ref()
                .filter(|_| pane.gate.slow())?
                .overlay()
        }

        /// Brings the predictions drawn over the passing `block` in line
        /// with its overlay. Drawn only where `SGR 0` and a plain cursor
        /// move put the terminal back as the block left it; the last ones
        /// drawn stay until its next output otherwise.
        fn pass_ahead(&mut self, block: BlockId) {
            let Some((grid, parser)) = self.panes.get(&block).and_then(|p| p.term.as_ref()) else {
                return;
            };
            if !screen::passable(grid, parser) {
                return;
            }
            let wanted = self.overlay(block);
            if wanted.as_ref() == self.passed.as_ref().map(Passed::overlay) {
                return;
            }
            let erased = self.passed.take().map(|p| p.erase()).unwrap_or_default();
            let drawn = wanted.map(|o| screen::pass_ahead(grid, &o));
            let (bytes, passed) = drawn.unzip();
            self.passed = passed;
            write(
                &[erased, bytes.unwrap_or_default()].concat(),
                &mut self.ended,
            );
        }

        /// Redraws the composed screen where it changed.
        fn draw(&mut self) {
            let focus = self.focus;
            if let Some((find, (grid, _))) = self
                .finding
                .as_mut()
                .zip(self.panes.get(&focus).and_then(|pane| pane.term.as_ref()))
            {
                find.follow(grid);
            }
            if let Shown::Passing(block) = self.shown {
                return self.pass_ahead(block);
            }
            let Shown::Composed(last) = &self.shown else {
                return;
            };
            let visible = self.visible();
            let views: Vec<View<'_>> = visible
                .iter()
                .map(|(block, rect)| View {
                    block: *block,
                    rect: *rect,
                    grid: self.grid(*block),
                    overlay: self.overlay(*block),
                    float: self.floats.iter().any(|f| f.block == *block),
                })
                .collect();
            let mut frame = screen::compose(self.area, &views, self.focus);
            self.paint_find(&mut frame, &visible);
            self.paint_explorer(&mut frame, &visible);
            self.paint_pair(&mut frame, &visible);
            self.paint_rerun_line(&mut frame, &visible);
            let mut bytes = screen::render(last.as_ref(), &frame);
            // With no frame before (the layout or focus changed), `render`
            // takes the cursor to have the terminal's own colour; one the
            // frame thrown away gave it is put back here.
            if last.is_none() && self.coloured && frame.cursor_colour().is_none() {
                bytes.extend(screen::cursor_colour(None).into_bytes());
            }
            // Keys reach the focused block encoded as it asked for.
            let focused = views.iter().find(|v| v.block == self.focus);
            let wanted = focused.and_then(|v| v.grid).map(|g| modes(g, false));
            if wanted.is_some() && wanted != self.mirrored {
                bytes.extend(wanted.iter().flatten());
                self.mirrored = wanted;
            }
            write(&bytes, &mut self.ended);
            #[cfg(test)]
            {
                self.handed = bytes;
            }
            self.coloured = frame.cursor_colour().is_some();
            self.shown = Shown::Composed(Some(frame));
        }
    }

    impl Drop for Pane {
        fn drop(&mut self) {
            self.hang_up();
            self.reader.take().into_iter().for_each(join_within);
        }
    }

    /// Writes to the terminal; a terminal that stops taking output ends
    /// the client.
    fn write(bytes: &[u8], ended: &mut Option<Ended>) {
        if bytes.is_empty() {
            return;
        }
        let mut stdout = std::io::stdout();
        if stdout
            .write_all(bytes)
            .and_then(|()| stdout.flush())
            .is_err()
        {
            ended.get_or_insert(Ended::Stdout);
        }
    }

    fn bell() {
        let mut stdout = std::io::stdout();
        let _ = stdout.write_all(b"\x07").and_then(|()| stdout.flush());
    }

    fn parse_uuid(text: &OsString) -> Result<Uuid, String> {
        let text = text.to_str().ok_or("block id is not UTF-8")?;
        text.parse().map_err(|e| format!("block id: {e}"))
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        #[cfg(unix)]
        use rusty_mux_client::attach::{PANE, view_back};

        /// Records what a [`Rejoin`] is asked, in order.
        #[derive(Default)]
        struct Calls(Vec<&'static str>);

        impl Rejoin for Calls {
            fn fresh(&mut self, _: bool, _: &AtomicBool) -> Result<PathBuf, String> {
                self.0.push("fresh");
                Ok(PathBuf::from("fresh.sock"))
            }
            fn listen(&mut self) {
                self.0.push("listen");
            }
            fn settle(&mut self) {
                self.0.push("settle");
            }
            fn discard(&mut self) {
                self.0.push("discard");
            }
            fn datagram(&mut self, _: u16, _: [u8; 8], _: [u8; 32]) -> Result<PathBuf, String> {
                unreachable!("not asked here")
            }
            fn standby(&mut self) -> Result<PathBuf, String> {
                self.0.push("standby");
                Ok(PathBuf::from("standby.sock"))
            }
            fn pulses(&self) -> Pulses {
                Pulses::default()
            }
        }

        #[test]
        fn a_path_brought_back_is_listened_to_before_the_main_loop_hears() {
            let mut calls = Calls::default();
            let path = calls.fresh(false, &AtomicBool::new(false));
            let back = bring_back(&mut calls, path, |_| Ok(()));
            assert!(back.is_ok());
            // `settle` is left to the main loop; the pulse moved already.
            assert_eq!(calls.0, ["fresh", "listen"]);
        }

        #[test]
        fn a_path_not_brought_back_is_discarded_and_not_listened_to() {
            let mut calls = Calls::default();
            let path = calls.fresh(false, &AtomicBool::new(false));
            let back = bring_back(&mut calls, path, |_| Err::<(), _>(Missed::Dropped));
            assert!(matches!(back, Err(Missed::Dropped)));
            assert_eq!(calls.0, ["fresh", "discard"]);
        }

        fn idle() -> Standby {
            Standby {
                pulse: Pulse::default(),
                asks: false,
                moving: Moving::Idle,
                tries: 0,
                next: Instant::now(),
            }
        }

        fn taking() -> Standby {
            Standby {
                moving: Moving::Taking(Taking::default()),
                ..idle()
            }
        }

        #[cfg(unix)]
        fn block(n: u8) -> BlockId {
            BlockId::from_uuid(Uuid::from_bytes([n; 16]))
        }

        fn takeover(n: u8) -> Takeover {
            Takeover {
                client: rusty_mux_core::ClientId::from_uuid(Uuid::from_bytes([n; 16])),
                token: Uuid::from_bytes([n + 100; 16]),
            }
        }

        fn input(data: &[u8]) -> Action {
            Action::Input(data.to_vec())
        }

        fn aimed(action: Action) -> Aimed {
            Aimed {
                at: BlockId::from_uuid(Uuid::nil()),
                action,
            }
        }

        fn actions(held: &[Aimed]) -> Vec<&Action> {
            held.iter().map(|aimed| &aimed.action).collect()
        }

        #[test]
        fn actions_typed_during_a_move_are_held_in_order_up_to_a_detach() {
            let mut standby = taking();
            assert_eq!(standby.hold(aimed(input(b"ab"))), Held::Kept);
            assert_eq!(standby.hold(aimed(Action::Focus(Dir::Right))), Held::Kept);
            assert_eq!(standby.hold(aimed(Action::Detach)), Held::Kept);
            assert_eq!(
                standby.hold(aimed(input(b"c"))),
                Held::Full,
                "nothing after it"
            );
            let (after, held) = standby.finish(Ok(()), Instant::now());
            assert_eq!(after, After::Install(()));
            assert_eq!(
                actions(&held),
                [&input(b"ab"), &Action::Focus(Dir::Right), &Action::Detach]
            );
            // Once over, actions go straight through, and none come back.
            assert_eq!(standby.hold(aimed(input(b"e"))), Held::Now(input(b"e")));
            assert_eq!(standby.finish(Ok(()), Instant::now()).1, []);
        }

        #[test]
        fn actions_held_during_a_move_are_bounded() {
            let mut standby = taking();
            for _ in 0..HELD {
                assert_eq!(standby.hold(aimed(input(b"k"))), Held::Kept);
            }
            assert_eq!(standby.hold(aimed(input(b"k"))), Held::Full);
            assert_eq!(
                standby.hold(aimed(Action::Detach)),
                Held::Kept,
                "never dropped"
            );
            assert_eq!(standby.finish(Ok(()), Instant::now()).1.len(), HELD + 1);
        }

        #[test]
        fn actions_held_during_a_failed_move_are_given_back_to_take_on_ssh() {
            let mut standby = taking();
            assert_eq!(standby.hold(aimed(input(b"x"))), Held::Kept);
            let (after, held) =
                standby.finish::<()>(Err(Missed::Retry("no".into())), Instant::now());
            assert_eq!(after, After::Stay);
            assert_eq!(actions(&held), [&input(b"x")]);
        }

        #[test]
        fn a_loss_during_a_move_is_left_to_it_and_ignored_if_it_goes_through() {
            let mut standby = taking();
            // A heartbeat on the SSH control the move took over fails.
            assert!(!standby.lose());
            assert!(!standby.lose());
            assert_eq!(standby.finish(Ok(()), Instant::now()).0, After::Install(()));
            assert!(standby.lose(), "after the move, a loss is a loss");
        }

        #[test]
        fn a_loss_during_a_move_that_failed_before_any_client_moved_is_real() {
            let mut standby = taking();
            assert!(!standby.lose());
            let now = Instant::now();
            let (after, _) = standby.finish::<()>(Err(Missed::Retry("no".into())), now);
            assert_eq!(after, After::Lose(None));
            assert_eq!(
                (standby.tries, standby.next),
                (1, now + Duration::from_secs(2))
            );
            assert!(matches!(standby.moving, Moving::Idle));
        }

        #[test]
        fn a_move_broken_after_the_control_moved_loses_the_path_with_its_new_takeover() {
            let mut standby = taking();
            let missed = Missed::Broken("list".into(), takeover(7));
            let (after, _) = standby.finish::<()>(Err(missed), Instant::now());
            assert_eq!(after, After::Lose(Some(takeover(7))));
        }

        #[test]
        fn a_loss_while_an_offer_is_awaited_drops_the_offer() {
            let mut standby = Standby {
                moving: Moving::Asked(4),
                ..idle()
            };
            assert!(standby.lose());
            assert!(matches!(standby.moving, Moving::Idle));
        }

        /// A server at a fresh socket, its connections handed to `script`
        /// in turn.
        #[cfg(unix)]
        fn scripted(
            script: impl FnOnce(&std::os::unix::net::UnixListener) + Send + 'static,
        ) -> PathBuf {
            static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "rusty-mux-tui-unit-{}-{n}.sock",
                std::process::id()
            ));
            let _ = std::fs::remove_file(&path);
            let listener = std::os::unix::net::UnixListener::bind(&path).expect("bind");
            std::thread::spawn(move || script(&listener));
            path
        }

        /// Accepts a connection and answers its Hello with a Welcome
        /// giving `client` the token `taken`.
        #[cfg(unix)]
        fn welcome(
            listener: &std::os::unix::net::UnixListener,
            taken: Takeover,
        ) -> Conn<UnixStream> {
            let (stream, _) = listener.accept().expect("accept");
            let mut conn = Conn::new(stream);
            assert!(matches!(conn.recv().expect("hello"), Message::Hello { .. }));
            conn.send(&Message::Welcome {
                lazy_images: false,
                version: None,
                features: CONTROL.union(PANE),
                client: taken.client,
                cursor: None,
                token: Some(taken.token),
            })
            .expect("welcome");
            conn
        }

        #[cfg(unix)]
        fn plan(me: Takeover, window: Option<WindowId>, resumes: Vec<(BlockId, Takeover)>) -> Plan {
            Plan {
                me,
                next: 1,
                window,
                resumes,
            }
        }

        #[cfg(unix)]
        #[test]
        fn a_list_whose_answer_is_lost_breaks_the_move_with_the_new_takeover() {
            let (old, new) = (
                takeover(1),
                Takeover {
                    token: Uuid::from_bytes([9; 16]),
                    ..takeover(1)
                },
            );
            let socket = scripted(move |listener| {
                let mut conn = welcome(listener, new);
                // The List reaches the server, confirming `new`; no answer.
                assert!(matches!(conn.recv().expect("list"), Message::List { .. }));
            });
            let window = WindowId::from_uuid(Uuid::from_bytes([3; 16]));
            let missed = take_over(socket, plan(old, Some(window), Vec::new()), &NEVER).err();
            assert!(
                matches!(missed, Some(Missed::Broken(_, me)) if me == new),
                "the new takeover is kept"
            );
        }

        #[cfg(unix)]
        #[test]
        fn a_pane_failing_after_another_moved_breaks_the_move_with_the_new_takeover() {
            let (old, new) = (
                takeover(1),
                Takeover {
                    token: Uuid::from_bytes([9; 16]),
                    ..takeover(1)
                },
            );
            let (first, second) = (takeover(2), takeover(3));
            let socket = scripted(move |listener| {
                let _control = welcome(listener, new);
                let _moved = welcome(listener, first);
                // The second pane's connection ends before its Welcome.
                drop(listener.accept().expect("accept"));
                std::thread::sleep(Duration::from_millis(200));
            });
            let resumes = vec![(block(2), first), (block(3), second)];
            let missed = take_over(socket, plan(old, None, resumes), &NEVER).err();
            assert!(
                matches!(missed, Some(Missed::Broken(_, me)) if me == new),
                "the new takeover is kept"
            );
        }

        /// A connection's two ends: the client's, and the server's to
        /// read what the client sent.
        #[cfg(unix)]
        fn ends() -> (UnixStream, UnixStream) {
            UnixStream::pair().expect("pair")
        }

        /// A block's connection past its Welcome, continuing `who`.
        #[cfg(unix)]
        fn opened(block: BlockId, who: Takeover) -> (Opened, UnixStream) {
            let (near, far) = ends();
            let opened = Opened {
                block,
                conn: Conn::new(near.try_clone().expect("clone")),
                writer: Conn::new(near.try_clone().expect("clone")),
                stream: near,
                client: who.client,
                takeover: Some(who),
                resumed: Some(who),
                features: PANE,
                lazy_images: false,
            };
            (opened, far)
        }

        /// What the client sent on a connection, until it goes quiet.
        #[cfg(unix)]
        fn sent(far: &UnixStream) -> Vec<Message> {
            far.set_read_timeout(Some(Duration::from_millis(200)))
                .expect("timeout");
            let mut conn = Conn::new(far.try_clone().expect("clone"));
            std::iter::from_fn(|| conn.recv().ok()).collect()
        }

        /// The bytes typed among `messages`, in order.
        #[cfg(unix)]
        fn typed_in(messages: &[Message]) -> Vec<Vec<u8>> {
            messages
                .iter()
                .filter_map(|m| match m {
                    Message::Input { data, .. } => Some(data.clone()),
                    _ => None,
                })
                .collect()
        }

        /// The path back, with blocks A and B taken over.
        #[cfg(unix)]
        fn back(me: Takeover) -> (Back, UnixStream, UnixStream, UnixStream) {
            let (stream, control) = ends();
            let (a, a_far) = opened(block(1), takeover(11));
            let (b, b_far) = opened(block(2), takeover(12));
            let back = Back {
                socket: PathBuf::from("udp.sock"),
                conn: Conn::new(stream.try_clone().expect("clone")),
                writer: Conn::new(stream.try_clone().expect("clone")),
                stream,
                me,
                next: 50,
                window: None,
                layout: None,
                panes: vec![a, b],
            };
            (back, control, a_far, b_far)
        }

        /// A client showing blocks A and B side by side over SSH, A focused
        /// and leased, with what the server's ends of A and B receive.
        #[cfg(unix)]
        fn app(rejoin: Option<Box<dyn Rejoin>>) -> (App, Inbox<Input>, [UnixStream; 3]) {
            let (tx, inbox) = channel();
            let (stream, control) = ends();
            let (a, b) = (block(1), block(2));
            let mut app = App {
                socket: PathBuf::from("ssh.sock"),
                rejoiner: rejoin.map(|r| Rejoiner::spawn(r, tx.clone())),
                beat: None,
                pulse: Pulse::default(),
                standby: idle(),
                held: Vec::new(),
                kept: None,
                me: Some(takeover(1)),
                lost: None,
                abandoned: None,
                resumes: HashMap::new(),
                tx,
                control: Conn::new(stream.try_clone().expect("clone")),
                control_stream: stream,
                reader: None,
                joined: 0,
                predicting: false,
                next: 1,
                inspect: false,
                layouts: true,
                editing: true,
                floating: false,
                floats: Vec::new(),
                focusing: false,
                acting: false,
                follow: Follow::default(),
                session: None,
                listing: None,
                wanted: Wants::default(),
                gone: false,
                window: None,
                layout: Some(Layout::Split {
                    axis: rusty_mux_core::Axis::Columns,
                    share: rusty_mux_core::Share::HALF,
                    first: Box::new(Layout::Block(a)),
                    second: Box::new(Layout::Block(b)),
                }),
                zoomed: None,
                focus: a,
                panes: HashMap::new(),
                keys: Keys::default(),
                area: Size::new(80, 24).expect("size"),
                shown: Shown::Nothing,
                browsing: false,
                finding: None,
                exploring: None,
                pairing: None,
                pair_env: |_| None,
                split: None,
                arriving: None,
                cards: HashMap::new(),
                agents: HashMap::new(),
                rerun_line: None,
                opened: 0,
                mirrored: None,
                passed: None,
                coloured: false,
                handed: Vec::new(),
                no_win32: NoWin32Input::default(),
                pending: None,
                detaching: None,
                ended: None,
            };
            let (a_open, a_far) = opened(a, takeover(11));
            let (b_open, b_far) = opened(b, takeover(12));
            for opened in [a_open, b_open] {
                let pane = app.pane(opened);
                app.panes.insert(pane.block, pane);
            }
            app.panes.get_mut(&a).expect("A").leased = true;
            (app, inbox, [control, a_far, b_far])
        }

        /// A block's terminal after `input`.
        #[cfg(unix)]
        fn term(input: &[u8]) -> (Grid, AnsiParser) {
            let mut grid = Grid::new(10, 2);
            let mut parser = AnsiParser::new();
            parser.advance(&mut grid, input);
            (grid, parser)
        }

        /// What the last view change wrote.
        #[cfg(unix)]
        fn handed(app: &App) -> String {
            String::from_utf8(app.handed.clone()).expect("text")
        }

        #[cfg(unix)]
        const BACK: &str = "\x1b]112\x1b\\";

        #[cfg(unix)]
        #[test]
        fn a_cursor_colour_is_put_back_whichever_way_the_view_changes() {
            let (mut app, _inbox, _far) = app(None);
            let (a, b) = (block(1), block(2));
            app.panes.get_mut(&a).expect("A").term = Some(term(b"\x1b]12;#ff8000\x07"));
            app.panes.get_mut(&b).expect("B").term = Some(term(b""));

            // Passing A, whose program coloured the cursor, then B or the
            // split screen: the terminal's own colour comes back first.
            app.show(Shown::Passing(a));
            assert!(!handed(&app).contains(BACK), "nothing to put back yet");
            assert!(handed(&app).ends_with("\x1b]12;#ff8000\x1b\\"));
            app.show(Shown::Passing(b));
            assert!(handed(&app).starts_with(BACK), "{:?}", handed(&app));
            assert!(!handed(&app).contains("\x1b]12;"));
            app.show(Shown::Composed(None));
            assert!(handed(&app).contains(BACK), "{:?}", handed(&app));

            // The split screen focused on A, then on B, which has none.
            app.focus = a;
            app.draw();
            assert!(app.coloured);
            app.focus = b;
            app.draw();
            assert!(!app.coloured);
            // Nothing left to put back when B passes.
            app.show(Shown::Passing(b));
            assert!(!handed(&app).contains(BACK), "{:?}", handed(&app));
            // Focused on A again, then B passing.
            app.show(Shown::Composed(None));
            app.focus = a;
            app.draw();
            app.show(Shown::Passing(b));
            assert!(handed(&app).starts_with(BACK), "{:?}", handed(&app));
        }

        /// Moving the focus between split panes throws the composed frame
        /// away: a colour the old focus gave the cursor is still put back.
        #[cfg(unix)]
        #[test]
        fn a_cursor_colour_is_put_back_when_the_focus_moves() {
            let (mut app, _inbox, _far) = app(None);
            let (a, b) = (block(1), block(2));
            app.panes.get_mut(&a).expect("A").term = Some(term(b"\x1b]12;#ff8000\x07"));
            app.panes.get_mut(&b).expect("B").term = Some(term(b""));
            app.sync();
            app.draw();
            assert!(
                handed(&app).contains("\x1b]12;#ff8000\x1b\\"),
                "A is focused"
            );
            app.act(Action::Focus(Dir::Right));
            assert_eq!(app.focus, b);
            app.draw();
            assert!(handed(&app).contains(BACK), "{:?}", handed(&app));
            assert!(!app.coloured);
            // And back to A: its colour again.
            app.act(Action::Focus(Dir::Left));
            app.draw();
            assert!(handed(&app).contains("\x1b]12;#ff8000\x1b\\"));
        }

        #[cfg(unix)]
        fn window_id(n: u8) -> WindowId {
            WindowId::from_uuid(Uuid::from_bytes([n; 16]))
        }

        #[cfg(unix)]
        fn session_id(n: u8) -> SessionId {
            SessionId::from_uuid(Uuid::from_bytes([n; 16]))
        }

        /// The client of [`app`], on a server that keeps the focus, in
        /// window 7 of session 8.
        #[cfg(unix)]
        fn following() -> (App, Inbox<Input>, [UnixStream; 3]) {
            let (mut app, inbox, far) = app(None);
            app.focusing = true;
            app.inspect = true;
            app.window = Some(window_id(7));
            app.session = Some(session_id(8));
            (app, inbox, far)
        }

        #[cfg(unix)]
        fn focus_changed(block: Option<BlockId>) -> Message {
            Message::Event {
                seq: None,
                event: Event::FocusChanged {
                    window: window_id(7),
                    block,
                },
            }
        }

        #[cfg(unix)]
        #[test]
        fn a_focus_key_moves_at_once_and_tells_the_server() {
            let (mut app, _inbox, [control, _a, _b]) = following();
            let (a, b) = (block(1), block(2));
            app.act(Action::Focus(Dir::Right));
            assert_eq!(app.focus, b);
            let asked = sent(&control);
            assert!(
                asked
                    .iter()
                    .any(|m| matches!(m, Message::FocusBlock { block, .. } if *block == b)),
                "{asked:?}"
            );
            // The echo of an earlier move, then the answer: still on B.
            app.focus = a;
            app.act(Action::Focus(Dir::Right));
            let req = app.next - 1;
            app.on_control(focus_changed(Some(b)));
            app.on_control(Message::Done { req, created: None });
            assert_eq!(app.focus, b);
        }

        #[cfg(unix)]
        #[test]
        fn the_servers_focus_is_followed() {
            let (mut app, _inbox, _far) = following();
            let (a, b) = (block(1), block(2));
            // Another client moved it.
            app.on_control(focus_changed(Some(b)));
            assert_eq!(app.focus, b);
            // Moved here, then elsewhere before the answer: the later wins.
            app.act(Action::Focus(Dir::Left));
            assert_eq!(app.focus, a);
            let req = app.next - 1;
            app.on_control(focus_changed(Some(a)));
            app.on_control(focus_changed(Some(b)));
            assert_eq!(app.focus, a, "not before the answer");
            app.on_control(Message::Failed {
                req,
                reason: "late".into(),
                code: None,
            });
            assert_eq!(app.focus, b);
            // Another window's focus is not this one's.
            app.on_control(Message::Event {
                seq: None,
                event: Event::FocusChanged {
                    window: window_id(9),
                    block: Some(a),
                },
            });
            assert_eq!(app.focus, b);
        }

        /// Answers the List the client asked for last with `blocks` in
        /// window 7.
        #[cfg(unix)]
        fn answer_list(app: &mut App, control: &UnixStream, blocks: &[BlockId]) {
            let req = app.next - 1;
            let asked = sent(control);
            assert!(
                asked
                    .iter()
                    .any(|m| matches!(m, Message::List { req: r } if *r == req)),
                "{asked:?}"
            );
            for &block in blocks {
                app.on_control(Message::Entry {
                    req,
                    entry: Entry::Block {
                        block,
                        window: window_id(7),
                        size: Size::new(80, 24).expect("size"),
                        holder: None,
                        title: String::new(),
                        name: String::new(),
                        owner: None,
                        input: rusty_mux_core::InputMode::Open,
                        exited: false,
                    },
                });
            }
            app.on_control(Message::Done { req, created: None });
        }

        #[cfg(unix)]
        #[test]
        fn a_window_with_every_block_detached_stays_until_none_is_left() {
            let (mut app, _inbox, [control, _a, _b]) = following();
            let (a, b) = (block(1), block(2));
            app.on_control(Message::Event {
                seq: None,
                event: Event::LayoutChanged {
                    window: window_id(7),
                    layout: None,
                    zoomed: None,
                },
            });
            app.settle();
            // Both detached, still running: an empty window.
            answer_list(&mut app, &control, &[a, b]);
            assert!(app.ended.is_none());
            assert!(app.panes.is_empty(), "nothing shown, nothing leased");
            assert!(matches!(app.shown, Shown::Composed(_)));
            // A closes, then B: once none is left, the client ends.
            app.on_control(Message::Event {
                seq: None,
                event: Event::BlockClosed { block: a },
            });
            answer_list(&mut app, &control, &[b]);
            assert!(app.ended.is_none());
            app.on_control(Message::Event {
                seq: None,
                event: Event::BlockClosed { block: b },
            });
            answer_list(&mut app, &control, &[]);
            assert!(matches!(app.ended, Some(Ended::Closed)));
        }

        #[cfg(unix)]
        #[test]
        fn a_closed_window_ends_the_client_at_once() {
            let (mut app, _inbox, _far) = following();
            app.on_control(Message::Event {
                seq: None,
                event: Event::WindowClosed {
                    window: window_id(7),
                },
            });
            app.settle();
            assert!(matches!(app.ended, Some(Ended::Closed)));
        }

        #[cfg(unix)]
        #[test]
        fn another_client_runs_an_action_by_name_and_the_actions_are_told_once() {
            let (mut app, _inbox, [control, _a, _b]) = app(None);
            let (a, b) = (block(1), block(2));
            let ask = |app: &mut App, name: &str| {
                app.on_control(Message::ActionRun {
                    action: name.into(),
                    by: rusty_mux_core::ClientId::from_uuid(Uuid::new_v4()),
                })
            };
            // Without the capability the server never asks, and a stray ask
            // does nothing.
            app.floating = true;
            ask(&mut app, "float");
            assert!(sent(&control).is_empty());
            app.acting = true;
            app.tell_actions();
            let told = sent(&control);
            let [Message::SetActions { actions, .. }] = told.as_slice() else {
                panic!("{told:?}");
            };
            assert_eq!(actions.len(), actions::NAMES.len());
            // A named action runs as the key would; a name never told, or
            // typing, does nothing.
            ask(&mut app, "float");
            assert!(sent(&control).iter().any(|m| matches!(
                m,
                Message::PlaceFloat { block, .. } if *block == a
            )));
            ask(&mut app, "no-such-action");
            ask(&mut app, "input");
            assert!(sent(&control).is_empty());
            let _ = b;
        }

        #[cfg(unix)]
        #[test]
        fn float_keys_ask_the_server_and_edit_the_floats_place() {
            let (mut app, _inbox, [control, _a, _b]) = app(None);
            let (a, b) = (block(1), block(2));
            // Not a float yet: nothing to raise, move or resize.
            app.floating = true;
            app.act(Action::Float);
            let at = FloatRect::new(20, 20, 60, 60).expect("a float");
            let placed = |m: &Message, block: BlockId, at: FloatRect| matches!(m, Message::PlaceFloat { block: k, at: t, .. } if *k == block && *t == at);
            assert!(sent(&control).iter().any(|m| placed(m, a, at)));
            // Once told it floats, the keys edit its place.
            app.floats = vec![Float { block: a, at }];
            app.act(Action::Move(Dir::Left));
            app.act(Action::Resize(Dir::Down));
            app.act(Action::Stack { top: false });
            app.act(Action::Float);
            let asked = sent(&control);
            let moved = FloatRect::new(15, 20, 60, 60).expect("a float");
            let taller = FloatRect::new(20, 20, 60, 65).expect("a float");
            assert!(asked.iter().any(|m| placed(m, a, moved)), "{asked:?}");
            assert!(asked.iter().any(|m| placed(m, a, taller)), "{asked:?}");
            assert!(asked.iter().any(|m| matches!(
                m,
                Message::StackFloat { block, top: false, .. } if *block == a
            )));
            // Already floating: no second place. A tile has no stack.
            assert_eq!(asked.iter().filter(|m| placed(m, a, at)).count(), 0);
            app.focus = b;
            app.act(Action::Stack { top: true });
            assert!(sent(&control).is_empty());
            // Without the capability every key rings.
            app.floating = false;
            app.act(Action::Float);
            assert!(sent(&control).is_empty());
        }

        #[cfg(unix)]
        #[test]
        fn a_float_out_of_the_layout_takes_keys_and_is_reached_by_cycling() {
            let (mut app, _inbox, [control, _a, _b]) = app(None);
            let (a, b) = (block(1), block(2));
            app.floating = true;
            app.layout = Some(Layout::Block(b));
            let at = FloatRect::new(20, 20, 60, 60).expect("a float");
            app.floats = vec![Float { block: a, at }];
            app.focus = b;
            app.act(Action::Cycle);
            assert_eq!(app.focus, a, "the float, over the tile it covers");
            app.act(Action::Stack { top: false });
            assert!(sent(&control).iter().any(|m| matches!(
                m,
                Message::StackFloat { block, top: false, .. } if *block == a
            )));
            app.act(Action::Cycle);
            assert_eq!(app.focus, b, "and back, wrapping");
        }

        #[cfg(unix)]
        #[test]
        fn a_tile_floated_while_drawn_changes_layout_and_floats_together() {
            let (mut app, _inbox, [_control, _a, _b]) = app(None);
            let (a, b) = (block(1), block(2));
            app.show(Shown::Composed(None));
            // `a` fills the left of the screen: it must not be bordered as a
            // float, with its old rect, before the layout moves on.
            app.relayout(Some(Layout::Block(b)), None);
            let at = FloatRect::new(0, 0, 50, 50).expect("a float");
            app.refloat(vec![Float { block: a, at }]);
            assert!(app.pending.is_none());
            assert_eq!(app.floats.len(), 1);
            let shown: Vec<BlockId> = app.visible().iter().map(|(k, _)| *k).collect();
            assert_eq!(shown, vec![b, a]);
        }

        #[cfg(unix)]
        #[test]
        fn a_float_closed_or_returned_is_held_until_the_layout_tells() {
            let (mut app, _inbox, [_control, _a, _b]) = app(None);
            let (a, b) = (block(1), block(2));
            let at = FloatRect::new(20, 20, 60, 60).expect("a float");
            app.layout = Some(Layout::Block(b));
            app.floats = vec![Float { block: a, at }];
            app.sync();
            assert!(app.panes.contains_key(&a), "its connection is open");
            // Told first that it floats no more: not detached yet.
            app.refloat(Vec::new());
            assert!(app.panes.contains_key(&a), "the connection is kept");
            assert!(app.pending.as_ref().is_some_and(|p| p.leaving.contains(&a)));
            // The layout then takes it back: it stays.
            let layout: Layout = format!("cols50({a},{b})").parse().expect("a layout");
            app.relayout(Some(layout), None);
            assert!(app.pending.is_none());
            assert!(app.panes.contains_key(&a), "no flicker, no lost lease");
        }

        #[cfg(unix)]
        #[test]
        fn a_closed_window_takes_its_floats_with_it() {
            let (mut app, _inbox, [_control, _a, _b]) = app(None);
            let (a, b) = (block(1), block(2));
            let at = FloatRect::new(20, 20, 60, 60).expect("a float");
            app.window = Some(window_id(7));
            app.layout = Some(Layout::Block(b));
            app.floats = vec![Float { block: a, at }];
            app.sync();
            app.on_control(Message::Event {
                seq: None,
                event: Event::WindowClosed {
                    window: window_id(7),
                },
            });
            assert!(app.pending.is_some(), "held until the blocks drain");
            for block in [a, b] {
                app.drained(block);
            }
            app.settle();
            assert!(app.floats.is_empty());
            assert!(app.visible().is_empty());
        }

        #[cfg(unix)]
        #[test]
        fn a_held_cycle_is_aimed_and_replayed_with_the_keys_after_it() {
            let (mut app, _inbox, [_control, _a_far, _b]) = app(None);
            let (a, b) = (block(1), block(2));
            let at = FloatRect::new(20, 20, 60, 60).expect("a float");
            app.layout = Some(Layout::Block(b));
            app.floats = vec![Float { block: a, at }];
            app.focus = b;
            app.sync();
            let aimed = app.aim(Action::Cycle).expect("a block to cycle to");
            assert_eq!(aimed.at, a);
            app.replay(vec![
                aimed,
                Aimed {
                    at: a,
                    action: Action::Input(b"x".to_vec()),
                },
            ]);
            assert_eq!(app.focus, a);
        }

        #[cfg(unix)]
        #[test]
        fn a_block_floated_is_no_longer_leaving() {
            let (mut app, _inbox, [_control, _a, _b]) = app(None);
            let (a, b) = (block(1), block(2));
            // The layout change that floats `a` comes first and holds.
            app.relayout(Some(Layout::Block(b)), None);
            assert!(app.pending.as_ref().is_some_and(|p| p.leaving.contains(&a)));
            let at = FloatRect::new(20, 20, 60, 60).expect("a float");
            app.refloat(vec![Float { block: a, at }]);
            assert!(app.pending.is_none(), "settled once the float is told");
            assert_eq!(app.layout, Some(Layout::Block(b)));
            let shown: Vec<BlockId> = app.visible().iter().map(|(k, _)| *k).collect();
            assert_eq!(shown, vec![b, a]);
        }

        #[cfg(unix)]
        #[test]
        fn layout_keys_ask_the_server() {
            let (mut client, _inbox, [control, _a, _b]) = app(None);
            let (a, b) = (block(1), block(2));
            client.act(Action::Resize(Dir::Right));
            client.act(Action::Resize(Dir::Down));
            client.act(Action::Swap { next: true });
            client.act(Action::DetachBlock);
            let asked = sent(&control);
            let wider = asked.iter().any(|m| {
                matches!(m, Message::ResizeSplit { block, axis: Axis::Columns, share, .. }
                    if *block == a && share.percent() == 55)
            });
            assert!(wider, "{asked:?}");
            // No split along the rows: nothing asked.
            assert!(!asked.iter().any(|m| matches!(
                m,
                Message::ResizeSplit {
                    axis: Axis::Rows,
                    ..
                }
            )));
            assert!(asked.iter().any(|m| matches!(
                m,
                Message::SwapBlocks { block, other, .. } if *block == a && *other == b
            )));
            assert!(asked.iter().any(|m| matches!(
                m,
                Message::DetachBlock { block, .. } if *block == a
            )));

            // A server that cannot edit layouts is not asked.
            let (mut old, _inbox, [control, _a, _b]) = app(None);
            old.editing = false;
            old.act(Action::DetachBlock);
            assert!(sent(&control).is_empty());
        }

        #[cfg(unix)]
        fn activate(app: &mut App, window: WindowId) {
            app.on_control(Message::Event {
                seq: None,
                event: Event::ActiveWindowChanged {
                    session: session_id(8),
                    window: Some(window),
                },
            });
        }

        /// The List last sent on `control`, which must be `req`.
        #[cfg(unix)]
        fn listed_as(control: &UnixStream, req: u64) {
            let asked = sent(control);
            assert!(
                asked
                    .iter()
                    .any(|m| matches!(m, Message::List { req: r } if *r == req)),
                "{asked:?}"
            );
        }

        /// Answers List `req` with windows 7, 9 and 10, each showing one
        /// block of its own, focused.
        #[cfg(unix)]
        fn answer_windows(app: &mut App, req: u64) {
            for n in [7, 9, 10] {
                let block = block(n);
                app.on_control(Message::Entry {
                    req,
                    entry: Entry::Window {
                        window: window_id(n),
                        session: session_id(8),
                        name: String::new(),
                        layout: Some(Layout::Block(block)),
                        zoomed: None,
                        focused: Some(block),
                    },
                });
            }
            app.on_control(Message::Done { req, created: None });
            app.settle();
        }

        #[test]
        fn a_new_session_gets_a_generated_name_where_the_server_makes_them() {
            assert_eq!(first_session_name(CONTROL), "");
            assert_eq!(first_session_name(Features::CHECKPOINT_V6), "main");
        }

        #[cfg(unix)]
        #[test]
        fn the_sessions_active_window_is_followed() {
            let (mut app, _inbox, [control, _a, _b]) = following();
            let other = window_id(9);
            activate(&mut app, other);
            let req = app.next - 1;
            listed_as(&control, req);
            answer_windows(&mut app, req);
            assert_eq!(app.window, Some(other));
            assert_eq!(app.layout, Some(Layout::Block(block(9))));
            assert_eq!(app.focus, block(9));
        }

        /// Moves of the active window while a List is in flight are not
        /// lost: the latest is shown, after one more List.
        #[cfg(unix)]
        #[test]
        fn active_window_moves_during_a_list_end_on_the_latest() {
            let (mut app, _inbox, [control, _a, _b]) = following();
            // 7 → 9, then 9 → 10 before the first answer.
            activate(&mut app, window_id(9));
            let first = app.next - 1;
            activate(&mut app, window_id(10));
            assert_eq!(app.next - 1, first, "one List in flight");
            answer_windows(&mut app, first);
            assert_eq!(
                app.window,
                Some(window_id(7)),
                "the stale answer is not shown"
            );
            let second = app.next - 1;
            assert_ne!(second, first);
            listed_as(&control, second);
            answer_windows(&mut app, second);
            assert_eq!(app.window, Some(window_id(10)));
            assert_eq!(app.focus, block(10));

            // 10 → 9 → 10 again: back where it was, after all.
            activate(&mut app, window_id(9));
            let third = app.next - 1;
            activate(&mut app, window_id(10));
            answer_windows(&mut app, third);
            let fourth = app.next - 1;
            assert_ne!(fourth, third, "the move back is asked too");
            answer_windows(&mut app, fourth);
            assert_eq!(app.window, Some(window_id(10)));
        }

        /// A move of the active window while the empty layout's List is in
        /// flight is shown, and the empty window's question still answered.
        #[cfg(unix)]
        #[test]
        fn an_active_window_move_during_a_blocks_list_is_shown() {
            let (mut app, _inbox, [control, _a, _b]) = following();
            app.on_control(Message::Event {
                seq: None,
                event: Event::LayoutChanged {
                    window: window_id(7),
                    layout: None,
                    zoomed: None,
                },
            });
            app.settle();
            let probe = app.next - 1;
            listed_as(&control, probe);
            activate(&mut app, window_id(9));
            // The probe's answer: no block left in 7, yet 9 is to be shown.
            app.on_control(Message::Done {
                req: probe,
                created: None,
            });
            assert!(app.ended.is_none(), "a window to show is still asked for");
            let req = app.next - 1;
            assert_ne!(req, probe);
            listed_as(&control, req);
            answer_windows(&mut app, req);
            // (Opening 9's block fails here, there being no server.)
            assert!(!matches!(app.ended, Some(Ended::Closed)));
            assert_eq!(app.window, Some(window_id(9)));
            assert_eq!(app.layout, Some(Layout::Block(block(9))));
        }

        /// The server answers each request before announcing what it did:
        /// the first move's echo, arriving after its answer, must not pull
        /// the focus back while the second is in flight, nor after.
        #[cfg(unix)]
        #[test]
        fn quick_moves_hold_in_the_servers_order() {
            let (mut app, _inbox, [_control, _a, _b]) = following();
            let (a, b) = (block(1), block(2));
            app.act(Action::Focus(Dir::Right));
            let first = app.next - 1;
            app.act(Action::Focus(Dir::Left));
            let second = app.next - 1;
            assert_eq!(app.focus, a);
            for message in [
                Message::Done {
                    req: first,
                    created: None,
                },
                focus_changed(Some(b)),
                Message::Done {
                    req: second,
                    created: None,
                },
            ] {
                app.on_control(message);
                assert_eq!(app.focus, a);
            }
            app.on_control(focus_changed(Some(a)));
            assert_eq!(app.focus, a);
        }

        /// [`following`], on a path that can be lost and brought back.
        #[cfg(unix)]
        fn following_on_a_path() -> (App, Inbox<Input>, [UnixStream; 3]) {
            let (mut app, inbox, far) = app(Some(Box::new(Never)));
            app.focusing = true;
            app.inspect = true;
            app.window = Some(window_id(7));
            app.session = Some(session_id(8));
            (app, inbox, far)
        }

        /// The workspace calls among `messages`: the path asked, if any.
        #[cfg(unix)]
        fn workspace_calls(messages: &[Message]) -> Vec<(u64, Option<String>)> {
            messages
                .iter()
                .filter_map(|m| match m {
                    Message::BlockCall {
                        req, method, args, ..
                    } if method == "terminal.workspace-list" => {
                        let path = args.iter().find_map(|(k, v)| match v {
                            Value::Text(t) if k == "path" => Some(t.clone()),
                            _ => None,
                        });
                        Some((*req, path))
                    }
                    _ => None,
                })
                .collect()
        }

        /// Says `message` as `block`'s own connection.
        #[cfg(unix)]
        fn pane_says(app: &mut App, block: BlockId, message: Message) {
            let generation = app.panes[&block].generation;
            app.on_pane((block, generation), message);
        }

        /// The workspace tree needs the server's call and the lease: without
        /// either it asks for nothing and does not open.
        #[cfg(unix)]
        #[test]
        fn the_workspace_tree_needs_the_call_and_the_lease() {
            let (mut app, _inbox, far) = app(None);
            app.panes.get_mut(&block(1)).expect("A").workspace = false;
            app.act(Action::Explorer);
            assert!(app.exploring.is_none(), "the server lacks the call");
            app.panes.get_mut(&block(1)).expect("A").workspace = true;
            app.panes.get_mut(&block(1)).expect("A").leased = false;
            app.act(Action::Explorer);
            assert!(app.exploring.is_none(), "no lease");
            assert!(workspace_calls(&sent(&far[1])).is_empty());
        }

        /// The pairing overlay takes its keys (none reach the program), asks
        /// before it makes a token, shows the code, and a key drops it.
        #[cfg(unix)]
        #[test]
        fn the_pairing_overlay_takes_its_keys_and_drops_the_token_on_close() {
            use std::os::unix::fs::PermissionsExt;
            fn ctl() -> std::path::PathBuf {
                std::env::temp_dir().join(format!("rusty-mux-tuictl-{}", std::process::id()))
            }
            fn env(name: &str) -> Option<String> {
                let dir = std::env::temp_dir();
                match name {
                    "RUSTY_MUX_PAIR_FILE" => Some(dir.join("pairing-tui").display().to_string()),
                    "RUSTY_MUX_PAIR_ADDRESS" => Some("100.64.0.1:7000".into()),
                    "RUSTY_MUX_CTL" => Some(ctl().display().to_string()),
                    _ => None,
                }
            }
            std::fs::write(
                ctl(),
                "#!/bin/sh\nprintf 'QR\\nrustymux://pair?t=0\\nvalid until 5, once, for me\\n'\n",
            )
            .expect("script");
            std::fs::set_permissions(ctl(), std::fs::Permissions::from_mode(0o755)).expect("chmod");
            // Exec fails with "text file busy" while a fork elsewhere still
            // holds the script's write descriptor; wait that out.
            for _ in 0..200 {
                match std::process::Command::new(ctl()).output() {
                    Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy => {
                        std::thread::sleep(std::time::Duration::from_millis(10));
                    }
                    _ => break,
                }
            }
            let (mut app, _inbox, far) = app(None);
            app.pair_env = env;
            // The shortcut and the principal in one read stay in the overlay.
            app.take(Input::Keys(b"\x1dPts:carol@example.com\r".to_vec()));
            assert!(app.pairing.is_some(), "opened and kept the typing");
            assert!(typed_in(&sent(&far[1])).is_empty(), "nothing typed in");
            assert!(
                !app.pairing.as_ref().is_some_and(Pair::holds_token),
                "asks first"
            );
            app.take(Input::Keys(b"y".to_vec()));
            assert!(app.pairing.as_ref().is_some_and(Pair::holds_token), "made");
            app.take(Input::Keys(b"q".to_vec()));
            assert!(app.pairing.is_none(), "closed, token dropped");
            assert!(typed_in(&sent(&far[1])).is_empty(), "nothing typed in");
            let _ = std::fs::remove_file(ctl());
        }

        /// Keys read together with the command that opens the tree go to the
        /// tree, not to the program under it.
        #[cfg(unix)]
        #[test]
        fn keys_batched_after_the_tree_opens_stay_in_the_tree() {
            let (mut app, _inbox, far) = app(None);
            app.take(Input::Keys(b"\x1dej\r".to_vec()));
            assert!(app.exploring.is_some(), "still open");
            assert!(typed_in(&sent(&far[1])).is_empty(), "nothing typed in");
        }

        /// The tree asks for the root, then a directory's listing when Enter
        /// opens it; a refusal shows and a key leaves it.
        #[cfg(unix)]
        #[test]
        fn the_workspace_tree_lists_the_root_then_a_directory() {
            let (mut app, _inbox, far) = app(None);
            let a = block(1);
            app.act(Action::Explorer);
            assert!(app.exploring.is_some(), "opened");
            assert!(app.browsing, "composed, not passed through");
            // On the block's own connection, which holds the lease.
            assert!(workspace_calls(&sent(&far[0])).is_empty());
            let asked = workspace_calls(&sent(&far[1]));
            assert_eq!(asked.len(), 1);
            assert_eq!(asked[0].1, None, "the root has no path");
            // A reply to something else is not the tree's.
            let text = |req, text: &str| Message::Text {
                req,
                text: text.into(),
            };
            pane_says(&mut app, a, text(asked[0].0 + 100, ".\nd\tsrc"));
            assert!(app.exploring.as_ref().is_some_and(|o| o.explorer.waiting()));
            pane_says(&mut app, a, text(asked[0].0, ".\nd\tsrc\nf\ta"));
            app.take(Input::Keys(b"j\r".to_vec()));
            let asked = workspace_calls(&sent(&far[1]));
            assert_eq!(asked.len(), 1);
            assert_eq!(asked[0].1.as_deref(), Some("src"));
            // A refusal of the listing shows; it does not cost the lease.
            pane_says(
                &mut app,
                a,
                Message::Failed {
                    req: asked[0].0,
                    reason: "not listed".into(),
                    code: None,
                },
            );
            assert!(app.panes[&a].leased, "the lease stands");
            let open = app.exploring.as_ref().expect("still open");
            assert!(open.req.is_none() && !open.explorer.waiting());
            app.take(Input::Keys(b"q".to_vec()));
            assert!(app.exploring.is_none() && !app.browsing);
        }

        /// With the server's status calls the tree asks for the change marks
        /// and the stat of the cursor's row, once each; a refusal of either
        /// leaves the tree as it was.
        #[cfg(unix)]
        #[test]
        fn the_workspace_tree_asks_for_marks_and_the_cursors_stat() {
            let (mut app, _inbox, far) = app(None);
            let a = block(1);
            app.panes.get_mut(&a).expect("A").status = true;
            app.act(Action::Explorer);
            let list = workspace_calls(&sent(&far[1]))[0].0;
            let text = |req, text: &str| Message::Text {
                req,
                text: text.into(),
            };
            pane_says(&mut app, a, text(list, ".\nd\tsrc\nf\ta"));
            let calls: Vec<(u64, String)> = sent(&far[1])
                .into_iter()
                .filter_map(|m| match m {
                    Message::BlockCall {
                        req, method, args, ..
                    } if method.starts_with("terminal.workspace-")
                        && method != "terminal.workspace-list" =>
                    {
                        let path = args.iter().find_map(|(_, v)| match v {
                            Value::Text(t) => Some(t.as_str()),
                            _ => None,
                        });
                        Some((req, format!("{method} {}", path.unwrap_or(""))))
                    }
                    _ => None,
                })
                .collect();
            assert_eq!(calls.len(), 2, "the marks, and the root's stat");
            assert_eq!(calls[0].1, "terminal.workspace-touched ");
            assert_eq!(calls[1].1, "terminal.workspace-stat .");
            pane_says(&mut app, a, text(calls[0].0, ".\n.M\ta"));
            let stat = calls[1].0;
            // A refused stat is a miss: the cursor moving on asks again, for
            // the new row only.
            pane_says(
                &mut app,
                a,
                Message::Failed {
                    req: stat,
                    reason: "not statted".into(),
                    code: None,
                },
            );
            assert!(app.panes[&a].leased, "the lease stands");
            app.take(Input::Keys(b"j".to_vec()));
            let again = sent(&far[1]);
            assert_eq!(
                again
                    .iter()
                    .filter(|m| matches!(m, Message::BlockCall { method, .. }
                        if method == "terminal.workspace-stat"))
                    .count(),
                1
            );
        }

        /// `c` on a directory asks first: only `y` types the quoted `cd` into
        /// the block and closes the tree; any other key cancels.
        #[cfg(unix)]
        #[test]
        fn cd_types_into_the_block_only_after_a_yes() {
            let (mut app, _inbox, far) = app(None);
            let a = block(1);
            app.act(Action::Explorer);
            let list = workspace_calls(&sent(&far[1]))[0].0;
            pane_says(
                &mut app,
                a,
                Message::Text {
                    req: list,
                    text: ".\nd\tmy dir\nf\ta".into(),
                },
            );
            app.take(Input::Keys(b"jc".to_vec()));
            assert!(typed_in(&sent(&far[1])).is_empty(), "asked, not typed");
            // Anything but `y` cancels, and is not read as a command.
            app.take(Input::Keys(b"n".to_vec()));
            assert!(app.exploring.is_some() && typed_in(&sent(&far[1])).is_empty());
            app.take(Input::Keys(b"c".to_vec()));
            app.take(Input::Keys(b"y".to_vec()));
            assert_eq!(typed_in(&sent(&far[1])), [b"cd -- 'my dir'\r".to_vec()]);
            assert!(app.exploring.is_none(), "closed");
        }

        /// A reply that replaces the question drops the pending `cd`: the `y`
        /// that follows types nothing.
        #[cfg(unix)]
        #[test]
        fn a_reply_cancels_a_pending_cd() {
            let (mut app, _inbox, far) = app(None);
            let a = block(1);
            app.act(Action::Explorer);
            let list = workspace_calls(&sent(&far[1]))[0].0;
            pane_says(
                &mut app,
                a,
                Message::Text {
                    req: list,
                    text: ".\nd\tsrc".into(),
                },
            );
            // Open `src`: its listing is in flight when `c` asks.
            app.take(Input::Keys(b"j\r".to_vec()));
            let src = workspace_calls(&sent(&far[1])).remove(0);
            assert_eq!(src.1.as_deref(), Some("src"));
            app.take(Input::Keys(b"c".to_vec()));
            assert!(app.exploring.as_ref().is_some_and(|o| o.cd.is_some()));
            pane_says(
                &mut app,
                a,
                Message::Text {
                    req: src.0,
                    text: "src\nf\tx".into(),
                },
            );
            assert!(app.exploring.as_ref().is_some_and(|o| o.cd.is_none()));
            app.take(Input::Keys(b"y".to_vec()));
            assert!(typed_in(&sent(&far[1])).is_empty(), "nothing typed");
        }

        /// A stat or change-marks reply that cancels a pending `cd` takes its
        /// question off the screen too, so a `y` is never offered for it.
        #[cfg(unix)]
        #[test]
        fn a_stat_or_marks_reply_removes_the_cd_question() {
            for method in ["terminal.workspace-stat", "terminal.workspace-touched"] {
                let (mut app, _inbox, far) = app(None);
                let a = block(1);
                app.panes.get_mut(&a).expect("A").status = true;
                app.act(Action::Explorer);
                let list = workspace_calls(&sent(&far[1]))[0].0;
                pane_says(
                    &mut app,
                    a,
                    Message::Text {
                        req: list,
                        text: ".\nd\tsrc".into(),
                    },
                );
                let req = sent(&far[1])
                    .iter()
                    .find_map(|m| match m {
                        Message::BlockCall { req, method: m, .. } if m == method => Some(*req),
                        _ => None,
                    })
                    .expect("asked for");
                app.take(Input::Keys(b"c".to_vec()));
                let asking = |app: &App| {
                    let open = app.exploring.as_ref().expect("open");
                    explorer::render(&open.explorer, 60, 8)
                        .iter()
                        .any(|l| l.contains("y = yes"))
                };
                assert!(asking(&app), "{method}: asked");
                let text = if method.ends_with("stat") {
                    "d\t0\t60"
                } else {
                    ".\n"
                };
                pane_says(
                    &mut app,
                    a,
                    Message::Text {
                        req,
                        text: text.into(),
                    },
                );
                assert!(app.exploring.as_ref().is_some_and(|o| o.cd.is_none()));
                assert!(!asking(&app), "{method}: question gone");
                app.take(Input::Keys(b"y".to_vec()));
                assert!(typed_in(&sent(&far[1])).is_empty(), "nothing typed");
            }
        }

        /// `o` on a file asks the block's own connection to start the editor
        /// in that block's workspace, as a program and argument (no shell
        /// text), and closes the tree.
        #[cfg(unix)]
        #[test]
        fn o_starts_the_editor_in_the_blocks_workspace_over_its_own_connection() {
            let (mut app, _inbox, far) = app(None);
            let a = block(1);
            app.window = Some(WindowId::from_uuid(rusty_uuid::Uuid::from_bytes([3; 16])));
            app.act(Action::Explorer);
            let list = workspace_calls(&sent(&far[1]))[0].0;
            pane_says(
                &mut app,
                a,
                Message::Text {
                    req: list,
                    text: ".\nf\ta b.rs".into(),
                },
            );
            app.take(Input::Keys(b"jo".to_vec()));
            assert!(app.exploring.is_some(), "open until the block exists");
            let launch = sent(&far[1])
                .into_iter()
                .find_map(|m| match m {
                    Message::CreateBlock { launch, .. } => Some(launch),
                    _ => None,
                })
                .expect("a launch on the block's connection");
            assert!(sent(&far[0]).is_empty(), "nothing on the control one");
            assert_eq!(launch.workspace_of, Some(a));
            assert_eq!(launch.cwd, None);
            let program = launch.program.expect("a program");
            assert_eq!(program.command, "sh");
            assert_eq!(program.args.last().map(String::as_str), Some("./a b.rs"));
            // The block exists: the tree closes, a zoom is left so it shows.
            app.zoomed = Some(a);
            let req = app.panes[&a].opened_req.expect("asked");
            let created = rusty_uuid::Uuid::from_bytes([9; 16]);
            pane_says(
                &mut app,
                a,
                Message::Done {
                    req,
                    created: Some(created),
                },
            );
            assert!(app.exploring.is_none(), "closed");
            assert_eq!(app.arriving, Some(BlockId::from_uuid(created)));
            assert!(
                sent(&far[0])
                    .iter()
                    .any(|m| matches!(m, Message::Unzoom { .. })),
                "the zoom is left"
            );
        }

        /// Without the bit, or the lease, nothing is sent and the tree says why.
        #[cfg(unix)]
        #[test]
        fn o_needs_the_bit_and_the_lease() {
            for (opening, leased) in [(false, true), (true, false)] {
                let (mut app, _inbox, far) = app(None);
                let a = block(1);
                app.window = Some(WindowId::from_uuid(rusty_uuid::Uuid::from_bytes([3; 16])));
                app.act(Action::Explorer);
                let list = workspace_calls(&sent(&far[1]))[0].0;
                pane_says(
                    &mut app,
                    a,
                    Message::Text {
                        req: list,
                        text: ".\nf\ta.rs".into(),
                    },
                );
                let pane = app.panes.get_mut(&a).expect("A");
                pane.opening = opening;
                pane.leased = leased;
                app.take(Input::Keys(b"jo".to_vec()));
                let launches = sent(&far[1])
                    .into_iter()
                    .filter(|m| matches!(m, Message::CreateBlock { .. }))
                    .count();
                assert_eq!(launches, 0, "bit {opening}, lease {leased}");
            }
        }

        /// A refusal of the launch is the launch's: the lease stands.
        #[cfg(unix)]
        #[test]
        fn a_refused_editor_launch_leaves_the_lease() {
            let (mut app, _inbox, far) = app(None);
            let a = block(1);
            app.window = Some(WindowId::from_uuid(rusty_uuid::Uuid::from_bytes([3; 16])));
            app.act(Action::Explorer);
            let list = workspace_calls(&sent(&far[1]))[0].0;
            pane_says(
                &mut app,
                a,
                Message::Text {
                    req: list,
                    text: ".\nf\ta.rs".into(),
                },
            );
            app.take(Input::Keys(b"jo".to_vec()));
            let req = app.panes[&a].opened_req.expect("asked");
            pane_says(
                &mut app,
                a,
                Message::Failed {
                    req,
                    reason: "the workspace root is unknown after a server restart".into(),
                    code: None,
                },
            );
            assert!(app.panes[&a].leased, "the lease stands");
            assert!(app.panes[&a].opened_req.is_none());
            let note = app.exploring.as_ref().and_then(|o| o.explorer.note());
            assert!(
                note.is_some_and(|n| n.starts_with("open refused: the workspace root")),
                "{note:?}"
            );
        }

        /// `]` moves the tree to the next shown block of the same card: the
        /// focus follows, its lease is asked for, the listing waits for it, and
        /// closing the tree gives the first block its focus back.
        #[cfg(unix)]
        #[test]
        fn a_card_key_moves_the_tree_to_the_cards_next_block_under_its_lease() {
            let (mut app, _inbox, far) = app(None);
            let (a, b) = (block(1), block(2));
            app.cards = [(a, "#1573".to_owned()), (b, "#1573".to_owned())].into();
            app.act(Action::Explorer);
            app.take(Input::Keys(b"]".to_vec()));
            assert_eq!(app.exploring.as_ref().map(|o| o.block), Some(b));
            assert_eq!(app.focus, b);
            let asked = sent(&far[2])
                .into_iter()
                .find_map(|m| match m {
                    Message::AcquireLease { req, .. } => Some(req),
                    _ => None,
                })
                .expect("the lease is asked for");
            assert!(workspace_calls(&sent(&far[2])).is_empty(), "not before it");
            pane_says(
                &mut app,
                b,
                Message::Done {
                    req: asked,
                    created: None,
                },
            );
            assert_eq!(workspace_calls(&sent(&far[2])).len(), 1, "now listed");
            app.take(Input::Keys(b"q".to_vec()));
            assert_eq!(app.focus, a, "the first block has the focus back");
        }

        /// A peer is read under a lease taken for listing (D380): it lists and
        /// opens directories, but `c` and `o` send no input and launch nothing,
        /// and the origin block keeps both.
        #[cfg(unix)]
        #[test]
        fn a_peer_tree_lists_but_grants_no_edit_or_input() {
            let (mut app, _inbox, far) = app(None);
            let (a, b) = (block(1), block(2));
            app.window = Some(WindowId::from_uuid(rusty_uuid::Uuid::from_bytes([3; 16])));
            app.cards = [(a, "#1573".to_owned()), (b, "#1573".to_owned())].into();
            // Status is advertised: the origin asks for marks and stats, a
            // peer must not.
            for id in [a, b] {
                app.panes.get_mut(&id).expect("pane").status = true;
            }
            app.act(Action::Explorer);
            assert!(!app.exploring.as_ref().expect("open").view_only, "origin");
            app.take(Input::Keys(b"]".to_vec()));
            assert!(app.exploring.as_ref().expect("open").view_only);
            let mut seen = sent(&far[2]);
            let asked = seen
                .iter()
                .find_map(|m| match m {
                    Message::AcquireLease { req, .. } => Some(*req),
                    _ => None,
                })
                .expect("asked");
            pane_says(
                &mut app,
                b,
                Message::Done {
                    req: asked,
                    created: None,
                },
            );
            seen = sent(&far[2]);
            let list = workspace_calls(&seen)[0].0;
            pane_says(
                &mut app,
                b,
                Message::Text {
                    req: list,
                    text: ".\nd\tsrc\nf\ta.rs".into(),
                },
            );
            // Listing still works: a directory is fetched.
            app.take(Input::Keys(b"j\r".to_vec()));
            seen.extend(sent(&far[2]));
            assert_eq!(workspace_calls(&seen).len(), 2, "listed src");
            // Edit and cd are refused, and `y` after `c` types nothing.
            app.take(Input::Keys(b"jjo".to_vec()));
            app.take(Input::Keys(b"ky".to_vec()));
            app.take(Input::Keys(b"c".to_vec()));
            app.take(Input::Keys(b"y".to_vec()));
            seen.extend(sent(&far[2]));
            let acted = seen
                .iter()
                .filter(|m| matches!(m, Message::CreateBlock { .. } | Message::Input { .. }))
                .count();
            assert_eq!(acted, 0, "no launch, no input");
            let methods: Vec<&String> = seen
                .iter()
                .filter_map(|m| match m {
                    Message::BlockCall { method, .. } => Some(method),
                    _ => None,
                })
                .collect();
            assert!(
                methods.iter().all(|m| *m == "terminal.workspace-list"),
                "only listings: {methods:?}"
            );
            assert!(app.exploring.is_some(), "still open to read");
        }

        /// Reading a peer resizes nothing and gives up no lease the user held:
        /// the origin keeps its own while the tree is on the peer and after it
        /// closes (D380 (5)); the peer's lease, taken for listing, is given back.
        #[cfg(unix)]
        #[test]
        fn a_peer_tree_neither_resizes_it_nor_gives_up_the_origins_lease() {
            let (mut app, _inbox, far) = app(None);
            let (a, b) = (block(1), block(2));
            app.cards = [(a, "#1573".to_owned()), (b, "#1573".to_owned())].into();
            app.act(Action::Explorer);
            sent(&far[1]);
            // The peer is not the size its place gives it, so a fit would resize it.
            app.panes.get_mut(&b).expect("B").term = Some(term(b""));
            app.panes.get_mut(&b).expect("B").sizing = None;
            app.take(Input::Keys(b"]".to_vec()));
            let asked = lease_asked(&sent(&far[2])).expect("asked");
            pane_says(
                &mut app,
                b,
                Message::Done {
                    req: asked,
                    created: None,
                },
            );
            let at_b = sent(&far[2]);
            assert!(
                !at_b.iter().any(|m| matches!(m, Message::Resize { .. })),
                "the peer is not resized: {at_b:?}"
            );
            let at_a = sent(&far[1]);
            assert!(!released(&at_a), "the origin's lease stands: {at_a:?}");
            assert!(app.panes[&a].leased);
            app.take(Input::Keys(b"q".to_vec()));
            assert_eq!(app.focus, a);
            assert!(released(&sent(&far[2])), "the peer's lease is given back");
            let at_a = sent(&far[1]);
            assert!(!released(&at_a), "nor on leaving: {at_a:?}");
            assert!(lease_asked(&at_a).is_none(), "and not asked again");
            assert!(app.panes[&a].leased);
        }

        /// Cycling through the card's blocks back to the origin gives its own
        /// tree again: status asked for, and its actions allowed.
        #[cfg(unix)]
        #[test]
        fn cycling_back_to_the_origin_restores_its_status_and_actions() {
            let (mut app, _inbox, far) = app(None);
            let (a, b) = (block(1), block(2));
            app.cards = [(a, "#1573".to_owned()), (b, "#1573".to_owned())].into();
            app.panes.get_mut(&a).expect("A").status = true;
            app.act(Action::Explorer);
            app.take(Input::Keys(b"]".to_vec()));
            assert!(app.exploring.as_ref().expect("open").view_only);
            sent(&far[1]);
            app.take(Input::Keys(b"]".to_vec()));
            let open = app.exploring.as_ref().expect("open");
            assert_eq!((open.block, open.view_only), (a, false));
            let list = workspace_calls(&sent(&far[1]))[0].0;
            pane_says(
                &mut app,
                a,
                Message::Text {
                    req: list,
                    text: ".\nf\ta.rs".into(),
                },
            );
            let methods: Vec<String> = sent(&far[1])
                .into_iter()
                .filter_map(|m| match m {
                    Message::BlockCall { method, .. } => Some(method),
                    _ => None,
                })
                .collect();
            assert!(
                methods.iter().any(|m| m == "terminal.workspace-touched"),
                "status is asked for again: {methods:?}"
            );
        }

        /// A block with no card, or alone on its card, has nowhere to go; a
        /// lease held by another client is said, not taken.
        #[cfg(unix)]
        #[test]
        fn the_card_key_says_when_there_is_no_peer_or_the_lease_is_held() {
            let (mut app, _inbox, far) = app(None);
            let (a, b) = (block(1), block(2));
            app.act(Action::Explorer);
            app.take(Input::Keys(b"]".to_vec()));
            assert_eq!(app.exploring.as_ref().map(|o| o.block), Some(a));
            let note = app.exploring.as_ref().and_then(|o| o.explorer.note());
            assert_eq!(note, Some("this block has no card"));
            app.cards = [(a, "#1".to_owned()), (b, "#2".to_owned())].into();
            app.take(Input::Keys(b"]".to_vec()));
            let note = app.exploring.as_ref().and_then(|o| o.explorer.note());
            assert_eq!(note, Some("no other block of this card is shown here"));
            app.cards = [(a, "#1".to_owned()), (b, "#1".to_owned())].into();
            app.take(Input::Keys(b"]".to_vec()));
            let asked = sent(&far[2])
                .into_iter()
                .find_map(|m| match m {
                    Message::AcquireLease { req, .. } => Some(req),
                    _ => None,
                })
                .expect("asked");
            pane_says(
                &mut app,
                b,
                Message::Failed {
                    req: asked,
                    reason: "held by another client".into(),
                    code: None,
                },
            );
            assert!(workspace_calls(&sent(&far[2])).is_empty(), "nothing read");
            assert!(!app.panes[&b].leased);
        }

        /// The server refuses the change marks on an agent's block (D372): the
        /// tree stays unmarked and silent, the lease stands, and nothing asks
        /// again.
        #[cfg(unix)]
        #[test]
        fn a_refused_touched_call_leaves_the_tree_silent_and_is_not_repeated() {
            let (mut app, _inbox, far) = app(None);
            let a = block(1);
            app.panes.get_mut(&a).expect("A").status = true;
            app.act(Action::Explorer);
            let list = workspace_calls(&sent(&far[1]))[0].0;
            pane_says(
                &mut app,
                a,
                Message::Text {
                    req: list,
                    text: ".\nf\ta".into(),
                },
            );
            let asked = sent(&far[1]);
            let call = |m: &Message, name: &str| matches!(m, Message::BlockCall { method, .. } if method == name);
            let touched = asked
                .iter()
                .find_map(|m| match m {
                    Message::BlockCall { req, method, .. }
                        if method == "terminal.workspace-touched" =>
                    {
                        Some(*req)
                    }
                    _ => None,
                })
                .expect("touched is asked for");
            pane_says(
                &mut app,
                a,
                Message::Failed {
                    req: touched,
                    reason: "refused on agent blocks".into(),
                    code: None,
                },
            );
            assert!(app.panes[&a].leased, "the lease stands");
            assert!(app.exploring.is_some(), "the tree stays open");
            assert!(
                !sent(&far[1])
                    .iter()
                    .any(|m| call(m, "terminal.workspace-touched")),
                "not asked again"
            );
            let screen = explorer::render(&app.exploring.as_ref().expect("open").explorer, 60, 8);
            assert!(
                !screen.iter().any(|l| l.contains("refused")),
                "no note: {screen:?}"
            );
        }

        #[cfg(unix)]
        #[test]
        fn a_refused_touched_asks_touched_by_when_attribution_is_on() {
            let (mut app, _inbox, far) = app(None);
            let a = block(1);
            {
                let pane = app.panes.get_mut(&a).expect("A");
                pane.status = true;
                pane.attributed = true;
            }
            app.act(Action::Explorer);
            let list = workspace_calls(&sent(&far[1]))[0].0;
            pane_says(
                &mut app,
                a,
                Message::Text {
                    req: list,
                    text: ".\nf\ta".into(),
                },
            );
            let ask = |method: &str| {
                sent(&far[1]).iter().find_map(|m| match m {
                    Message::BlockCall { req, method: m, .. } if m == method => Some(*req),
                    _ => None,
                })
            };
            let touched = ask("terminal.workspace-touched").expect("touched is asked for");
            pane_says(
                &mut app,
                a,
                Message::Failed {
                    req: touched,
                    reason: "refused on agent blocks".into(),
                    code: None,
                },
            );
            let by = ask("terminal.workspace-touched-by").expect("touched-by follows the refusal");
            pane_says(
                &mut app,
                a,
                Message::Text {
                    req: by,
                    text: ".\n.M\ta".into(),
                },
            );
            let screen = explorer::render(&app.exploring.as_ref().expect("open").explorer, 90, 8);
            assert!(
                screen.iter().any(|l| l.contains("unverified")),
                "{screen:?}"
            );
            assert!(
                screen.iter().any(|l| l.contains('M') && l.contains('a')),
                "{screen:?}"
            );
        }

        /// A refusal that is not the listing's, such as input after the lease
        /// went, closes the tree: it reads by the lease.
        #[cfg(unix)]
        #[test]
        fn losing_the_lease_closes_the_workspace_tree() {
            let (mut app, _inbox, _far) = app(None);
            let a = block(1);
            app.act(Action::Explorer);
            assert!(app.exploring.is_some());
            pane_says(
                &mut app,
                a,
                Message::Failed {
                    req: 999,
                    reason: "not the lease holder".into(),
                    code: None,
                },
            );
            assert!(!app.panes[&a].leased);
            assert!(app.exploring.is_none() && !app.browsing, "closed");
        }

        /// A listing refused after the tree was closed and opened again is
        /// the old one's: it costs neither the new tree nor the lease.
        #[cfg(unix)]
        #[test]
        fn an_older_listings_refusal_leaves_the_new_tree_and_the_lease() {
            let (mut app, _inbox, far) = app(None);
            let a = block(1);
            app.act(Action::Explorer);
            let first = workspace_calls(&sent(&far[1]))[0].0;
            app.take(Input::Keys(b"q".to_vec()));
            assert!(app.exploring.is_none());
            app.act(Action::Explorer);
            let second = workspace_calls(&sent(&far[1]))[0].0;
            assert_ne!(first, second);
            pane_says(
                &mut app,
                a,
                Message::Failed {
                    req: first,
                    reason: "outside the workspace".into(),
                    code: None,
                },
            );
            assert!(app.panes[&a].leased, "the lease stands");
            assert!(app.exploring.as_ref().is_some_and(|o| o.explorer.waiting()));
            pane_says(
                &mut app,
                a,
                Message::Text {
                    req: second,
                    text: ".\nf\ta".into(),
                },
            );
            assert!(
                app.exploring
                    .as_ref()
                    .is_some_and(|o| !o.explorer.waiting())
            );
        }

        /// A re-run is asked under the lease, once at a time, and a refusal
        /// of it (the program still runs) is not the lease's.
        #[cfg(unix)]
        #[test]
        fn a_rerun_is_asked_once_and_its_refusal_leaves_the_lease() {
            let (mut app, _inbox, far) = app(None);
            let a = block(1);
            let rerun = |far: &UnixStream| {
                sent(far)
                    .into_iter()
                    .filter_map(|m| match m {
                        Message::BlockCall { req, method, .. } if method == "terminal.rerun" => {
                            Some(req)
                        }
                        _ => None,
                    })
                    .collect::<Vec<_>>()
            };
            app.act(Action::Rerun);
            let asked = rerun(&far[1]);
            assert_eq!(asked.len(), 1);
            app.act(Action::Rerun);
            assert!(rerun(&far[1]).is_empty(), "one at a time");
            pane_says(
                &mut app,
                a,
                Message::Failed {
                    req: asked[0],
                    reason: "the block's program is still running".into(),
                    code: None,
                },
            );
            assert!(app.panes[&a].leased, "the lease stands");
            assert!(app.panes[&a].rerunning.is_none());
            app.act(Action::Rerun);
            assert_eq!(rerun(&far[1]).len(), 1, "asked again once answered");
        }

        #[cfg(unix)]
        fn agent_of(card: &str) -> AgentMeta {
            AgentMeta {
                agent: "claude-builder".into(),
                role: "builder".into(),
                card: card.into(),
            }
        }

        /// An agent's block is a paid run from one key: the re-run names the
        /// agent and card first, `y` sends it and any other key cancels
        /// (card #1635).
        #[cfg(unix)]
        #[test]
        fn an_agents_re_run_asks_first_and_only_y_sends_it() {
            let (mut app, _inbox, far) = app(None);
            let a = block(1);
            app.agents.insert(a, agent_of("1635"));
            let calls = |far: &UnixStream| {
                sent(far)
                    .into_iter()
                    .filter(|m| matches!(m, Message::BlockCall { method, .. } if method == "terminal.rerun"))
                    .count()
            };
            app.act(Action::Rerun);
            let line = app.rerun_line.clone().expect("a question");
            assert!(line.asking);
            assert!(line.text.contains("claude-builder") && line.text.contains("1635"));
            assert!(
                matches!(app.shown, Shown::Composed(_)),
                "a lone block is composed so the line is drawn"
            );
            assert_eq!(calls(&far[1]), 0, "nothing sent before the answer");
            app.take(Input::Keys(b"n".to_vec()));
            assert!(app.rerun_line.is_none());
            assert_eq!(calls(&far[1]), 0, "cancelled");
            app.act(Action::Rerun);
            app.take(Input::Keys(b"y".to_vec()));
            assert!(app.rerun_line.is_none());
            assert_eq!(calls(&far[1]), 1, "y starts it");
        }

        /// The key and its answer read in one batch still answer the question.
        #[cfg(unix)]
        #[test]
        fn a_re_run_key_and_its_answer_in_one_read_start_it() {
            let (mut app, _inbox, far) = app(None);
            let a = block(1);
            app.agents.insert(a, agent_of("1635"));
            app.take(Input::Keys(b"\x1dry".to_vec()));
            assert!(app.rerun_line.is_none(), "answered");
            let calls = sent(&far[1])
                .into_iter()
                .filter(|m| matches!(m, Message::BlockCall { method, .. } if method == "terminal.rerun"))
                .count();
            assert_eq!(calls, 1);
            let typed = sent(&far[1])
                .into_iter()
                .any(|m| matches!(m, Message::Input { .. }));
            assert!(!typed, "the y was not typed into the block");
        }

        /// A refusal is shown, not only rung, and the next key dismisses it.
        #[cfg(unix)]
        #[test]
        fn a_re_runs_refusal_is_shown_until_a_key() {
            let (mut app, _inbox, far) = app(None);
            let a = block(1);
            app.act(Action::Rerun);
            let req = sent(&far[1])
                .into_iter()
                .find_map(|m| match m {
                    Message::BlockCall { req, method, .. } if method == "terminal.rerun" => {
                        Some(req)
                    }
                    _ => None,
                })
                .expect("asked");
            pane_says(
                &mut app,
                a,
                Message::Failed {
                    req,
                    reason: "start the run again from its card".into(),
                    code: None,
                },
            );
            let line = app.rerun_line.clone().expect("shown");
            assert!(!line.asking);
            assert!(line.text.contains("from its card"), "{}", line.text);
            app.take(Input::Keys(b"x".to_vec()));
            assert!(app.rerun_line.is_none());
        }

        /// At the bound on unanswered listings no more are asked, so none is
        /// forgotten: the first one's late refusal still is not the lease's.
        #[cfg(unix)]
        #[test]
        fn listings_unanswered_up_to_the_bound_are_not_asked_past_it() {
            let (mut app, _inbox, far) = app(None);
            let a = block(1);
            let mut asked = Vec::new();
            for _ in 0..LISTINGS {
                app.act(Action::Explorer);
                asked.extend(workspace_calls(&sent(&far[1])));
                app.take(Input::Keys(b"q".to_vec()));
            }
            assert_eq!(asked.len(), LISTINGS);
            app.act(Action::Explorer);
            assert!(workspace_calls(&sent(&far[1])).is_empty(), "not asked");
            let open = app.exploring.as_ref().expect("open, with a note");
            assert!(open.req.is_none() && !open.explorer.waiting());
            pane_says(
                &mut app,
                a,
                Message::Failed {
                    req: asked[0].0,
                    reason: "outside the workspace".into(),
                    code: None,
                },
            );
            assert!(app.panes[&a].leased, "the lease stands");
            assert!(app.exploring.is_some(), "and so does the tree");
        }

        /// A listing asked on a path given up is never answered: the path
        /// back closes the tree rather than leave it reading for ever, and a
        /// reply from the old path is not taken for a new one's.
        #[cfg(unix)]
        #[test]
        fn a_workspace_listing_lost_with_the_path_closes_the_tree() {
            let (mut app, _inbox, far) = app(Some(Box::new(Never)));
            let a = block(1);
            app.act(Action::Explorer);
            let old = workspace_calls(&sent(&far[1]));
            assert_eq!(old.len(), 1);
            assert!(app.exploring.as_ref().is_some_and(|o| o.explorer.waiting()));
            app.lose(false);
            let (mut back, _control, a_new, _b_new) = back(takeover(1));
            back.layout = Some(Shape {
                layout: app.layout.clone(),
                focused: Some(a),
                ..Shape::default()
            });
            app.take(Input::Rejoined(Ok(back)));
            assert!(app.exploring.is_none() && !app.browsing, "closed");
            // A reply from the old path finds nothing waiting.
            pane_says(
                &mut app,
                a,
                Message::Text {
                    req: old[0].0,
                    text: ".\nf\ta".into(),
                },
            );
            assert!(app.exploring.is_none());
            // Usable again once the new path holds the lease.
            app.panes.get_mut(&a).expect("A").leased = true;
            app.act(Action::Explorer);
            assert!(app.exploring.is_some());
            let asked = workspace_calls(&sent(&a_new));
            assert_eq!(asked.len(), 1, "asked on the new path");
            pane_says(
                &mut app,
                a,
                Message::Text {
                    req: asked[0].0,
                    text: ".\nf\ta".into(),
                },
            );
            let open = app.exploring.as_ref().expect("open");
            assert!(!open.explorer.waiting() && open.req.is_none());
        }

        /// Requests asked on a path given up are never answered: following
        /// and listing go on afresh on the path back.
        #[cfg(unix)]
        #[test]
        fn requests_lost_with_the_path_do_not_stall_following() {
            let (mut app, _inbox, _far) = following_on_a_path();
            let (a, b) = (block(1), block(2));
            app.act(Action::Focus(Dir::Right));
            activate(&mut app, window_id(9));
            assert!(app.listing.is_some());
            app.lose(false);
            let (mut back, control, _a_new, _b_new) = back(takeover(1));
            back.layout = Some(Shape {
                layout: app.layout.clone(),
                focused: Some(a),
                ..Shape::default()
            });
            app.take(Input::Rejoined(Ok(back)));
            assert_eq!(app.focus, a, "the server's focus, from the path's List");
            // The List is asked again on the path back.
            let req = app.next - 1;
            listed_as(&control, req);
            // Another client's move is followed at once.
            app.on_control(focus_changed(Some(b)));
            assert_eq!(app.focus, b);
            answer_windows(&mut app, req);
            assert_eq!(app.window, Some(window_id(9)));
        }

        /// A focus key held while the path was away moves the shared focus
        /// too, once it is back.
        #[cfg(unix)]
        #[test]
        fn a_focus_key_held_through_a_lost_path_tells_the_server() {
            let (mut app, _inbox, _far) = following_on_a_path();
            let b = block(2);
            // A move breaks, holding what is typed through the lost path.
            app.standby.moving = Moving::Taking(Taking::default());
            app.typed(input(b"kept"));
            app.take(Input::Moved(Err(Missed::Broken(
                "pane".into(),
                takeover(1),
            ))));
            app.typed(Action::Focus(Dir::Right));
            assert!(!app.held.is_empty(), "held for the path back");
            let (back, control, _a_new, _b_new) = back(takeover(1));
            app.take(Input::Rejoined(Ok(back)));
            assert_eq!(app.focus, b);
            let asked = sent(&control);
            assert!(
                asked
                    .iter()
                    .any(|m| matches!(m, Message::FocusBlock { block, .. } if *block == b)),
                "{asked:?}"
            );
        }

        /// The session's active window moved while the path was away, its
        /// event missed: the path back shows it at once, before anything
        /// held is taken. Keys typed into A are not A's to have any more,
        /// nor the new window's block's: neither gets them.
        #[cfg(unix)]
        #[test]
        fn an_active_window_moved_while_the_path_was_away_is_shown_before_held_keys() {
            let (mut app, _inbox, [_control, a_old, b_old]) = following_on_a_path();
            let c = block(3);
            app.standby.moving = Moving::Taking(Taking::default());
            app.typed(input(b"kept"));
            app.take(Input::Moved(Err(Missed::Broken(
                "pane".into(),
                takeover(1),
            ))));
            app.typed(input(b"held"));
            assert!(!app.held.is_empty());
            let (mut back, control, a_new, b_new) = back(takeover(1));
            back.window = Some(window_id(9));
            back.layout = Some(Shape {
                layout: Some(Layout::Block(c)),
                focused: Some(c),
                session: Some(session_id(8)),
                active: Some(window_id(9)),
                ..Shape::default()
            });
            app.take(Input::Rejoined(Ok(back)));
            assert_eq!(app.window, Some(window_id(9)));
            assert_eq!(app.focus, c);
            assert!(app.listing.is_none(), "nothing left to ask");
            assert!(app.kept.is_none() && app.held.is_empty(), "dropped");
            for far in [&a_old, &b_old, &a_new, &b_new, &control] {
                assert!(typed_in(&sent(far)).is_empty());
            }
        }

        #[cfg(unix)]
        #[test]
        fn the_view_back_is_the_sessions_active_window() {
            let entry = |entry| Message::Entry { req: 1, entry };
            let window = |n: u8| {
                entry(Entry::Window {
                    window: window_id(n),
                    session: session_id(8),
                    name: String::new(),
                    layout: Some(Layout::Block(block(n))),
                    zoomed: None,
                    focused: Some(block(n)),
                })
            };
            let session = |active: u8| {
                entry(Entry::Session {
                    session: session_id(8),
                    name: String::new(),
                    active: Some(window_id(active)),
                    generated: false,
                })
            };
            let (at, shape) = view_back(vec![session(9), window(7), window(9)], window_id(7));
            assert_eq!(at, window_id(9));
            assert_eq!(shape.layout, Some(Layout::Block(block(9))));
            let (at, shape) = view_back(vec![session(7), window(7), window(9)], window_id(7));
            assert_eq!(at, window_id(7));
            assert_eq!(shape.layout, Some(Layout::Block(block(7))));
            // The active window gone too: the client's own, as it is.
            let (at, _) = view_back(vec![session(9), window(7)], window_id(7));
            assert_eq!(at, window_id(7));
        }

        #[cfg(unix)]
        #[test]
        fn a_windows_shape_tells_its_sessions_active_window() {
            let entry = |entry| Message::Entry { req: 1, entry };
            let entries = vec![
                entry(Entry::Session {
                    session: session_id(5),
                    name: String::new(),
                    active: Some(window_id(5)),
                    generated: false,
                }),
                entry(Entry::Session {
                    session: session_id(8),
                    name: String::new(),
                    active: Some(window_id(9)),
                    generated: false,
                }),
                entry(Entry::Window {
                    window: window_id(7),
                    session: session_id(8),
                    name: String::new(),
                    layout: None,
                    zoomed: None,
                    focused: None,
                }),
            ];
            let shape = shape_of(entries, window_id(7)).expect("window 7");
            assert_eq!(shape.session, Some(session_id(8)));
            assert_eq!(shape.active, Some(window_id(9)));
            assert!(shape_of(Vec::new(), window_id(7)).is_none());
        }

        /// A window to show asked before the path was lost is overridden by
        /// the session's active window the path's List tells.
        #[cfg(unix)]
        #[test]
        fn a_show_asked_before_the_path_was_lost_yields_to_the_active_window() {
            let (mut app, _inbox, _far) = following_on_a_path();
            activate(&mut app, window_id(9));
            app.lose(false);
            let (mut back, _control, _a_new, _b_new) = back(takeover(1));
            back.layout = Some(Shape {
                layout: app.layout.clone(),
                session: Some(session_id(8)),
                active: Some(window_id(7)),
                ..Shape::default()
            });
            app.take(Input::Rejoined(Ok(back)));
            assert!(app.listing.is_none(), "7 shows already: nothing to ask");
            assert_eq!(app.window, Some(window_id(7)));
        }

        /// In an empty window the focus left over is no block to act on:
        /// keys for it ring the bell and nothing is sent.
        #[cfg(unix)]
        #[test]
        fn keys_in_an_empty_window_touch_no_block() {
            let (mut app, _inbox, [control, a_far, _b_far]) = following();
            app.on_control(Message::Event {
                seq: None,
                event: Event::LayoutChanged {
                    window: window_id(7),
                    layout: None,
                    zoomed: None,
                },
            });
            app.settle();
            answer_list(&mut app, &control, &[block(1)]);
            assert_eq!(app.focus, block(1), "the stale focus");
            for action in [
                input(b"x"),
                Action::Close,
                Action::DetachBlock,
                Action::ToggleZoom,
                Action::Split { beside: true },
                Action::Swap { next: true },
                Action::Resize(Dir::Right),
            ] {
                app.act(action);
            }
            let asked = sent(&control);
            assert!(
                !asked.iter().any(|m| matches!(
                    m,
                    Message::CloseBlock { .. }
                        | Message::DetachBlock { .. }
                        | Message::Zoom { .. }
                        | Message::Split { .. }
                        | Message::SwapBlocks { .. }
                        | Message::ResizeSplit { .. }
                )),
                "{asked:?}"
            );
            assert!(typed_in(&sent(&a_far)).is_empty());
        }

        /// A Close held for a block of the window left behind, on the path
        /// back into an empty active window, closes nothing.
        #[cfg(unix)]
        #[test]
        fn a_held_close_for_the_window_left_behind_closes_nothing() {
            let (mut app, _inbox, _far) = following_on_a_path();
            app.standby.moving = Moving::Taking(Taking::default());
            app.typed(input(b"kept"));
            app.take(Input::Moved(Err(Missed::Broken(
                "pane".into(),
                takeover(1),
            ))));
            app.typed(Action::Close);
            app.typed(input(b"held"));
            let (mut back, control, a_new, b_new) = back(takeover(1));
            back.window = Some(window_id(9));
            back.layout = Some(Shape {
                session: Some(session_id(8)),
                active: Some(window_id(9)),
                ..Shape::default()
            });
            app.take(Input::Rejoined(Ok(back)));
            assert_eq!(app.window, Some(window_id(9)));
            let asked = sent(&control);
            assert!(
                !asked
                    .iter()
                    .any(|m| matches!(m, Message::CloseBlock { .. })),
                "{asked:?}"
            );
            for far in [&a_new, &b_new, &control] {
                assert!(typed_in(&sent(far)).is_empty());
            }
        }

        /// An empty window with a block still detached in it stays open on
        /// the path back.
        #[cfg(unix)]
        #[test]
        fn an_empty_window_still_holding_a_block_stays_on_the_path_back() {
            let (mut app, _inbox, _far) = following_on_a_path();
            app.lose(false);
            let (mut back, control, _a_new, _b_new) = back(takeover(1));
            back.panes.clear();
            back.layout = Some(Shape {
                session: Some(session_id(8)),
                active: Some(window_id(7)),
                ..Shape::default()
            });
            app.take(Input::Rejoined(Ok(back)));
            answer_list(&mut app, &control, &[block(1)]);
            assert!(app.ended.is_none());
            assert_eq!(app.window, Some(window_id(7)));
            assert_eq!(app.layout, None);
            assert!(app.listing.is_none(), "nothing more to ask");
        }

        /// An empty window whose last blocks closed while the path was away
        /// ends the client once the path is back.
        #[cfg(unix)]
        #[test]
        fn an_empty_window_emptied_for_good_meanwhile_ends_on_the_path_back() {
            let (mut app, _inbox, _far) = following_on_a_path();
            app.lose(false);
            let (mut back, control, _a_new, _b_new) = back(takeover(1));
            back.panes.clear();
            back.layout = Some(Shape::default());
            app.take(Input::Rejoined(Ok(back)));
            assert!(app.ended.is_none());
            answer_list(&mut app, &control, &[]);
            assert!(matches!(app.ended, Some(Ended::Closed)));
        }

        /// A passing program's OSC 12 reaches the terminal as it is, even
        /// one its grid cannot tell from the default: it is put back too.
        #[cfg(unix)]
        #[test]
        fn a_passing_programs_cursor_colour_is_put_back_even_the_default_one() {
            let (mut app, _inbox, _far) = app(None);
            let (a, b) = (block(1), block(2));
            app.panes.get_mut(&a).expect("A").term = Some(term(b""));
            app.panes.get_mut(&b).expect("B").term = Some(term(b""));
            app.show(Shown::Passing(a));
            // A's program writes white; the raw bytes reach the terminal.
            let pane = app.panes.get_mut(&a).expect("A");
            let (grid, parser) = pane.term.as_mut().expect("A's terminal");
            parser.advance(grid, b"\x1b]12;#ffffff\x07");
            assert_eq!(screen::chosen_cursor(grid), None, "the grid can't tell");
            app.show(Shown::Passing(b));
            assert!(handed(&app).starts_with(BACK), "{:?}", handed(&app));
            app.show(Shown::Passing(a));
            app.show(Shown::Composed(None));
            assert!(handed(&app).contains(BACK), "{:?}", handed(&app));
        }

        /// The zoom moving from A to B drops A's pane before the view
        /// changes: what A's program did to the cursor is still put back.
        #[cfg(unix)]
        #[test]
        fn a_cursor_colour_is_put_back_after_the_block_that_gave_it_is_gone() {
            let (mut app, _inbox, _far) = app(None);
            let (a, b) = (block(1), block(2));
            app.panes.get_mut(&a).expect("A").term = Some(term(b"\x1b]12;#ff8000\x07"));
            app.zoomed = Some(a);
            app.sync();
            assert!(matches!(app.shown, Shown::Passing(x) if x == a));
            assert!(app.coloured);

            // B, dropped by the zoom on A, is open again when the zoom moves.
            let (b_open, _b_far) = opened(b, takeover(13));
            let mut pane = app.pane(b_open);
            pane.term = Some(term(b""));
            app.panes.insert(b, pane);
            app.zoomed = Some(b);
            app.sync();
            assert!(!app.panes.contains_key(&a), "A's pane is gone");
            assert!(matches!(app.shown, Shown::Passing(x) if x == b));
            assert!(handed(&app).starts_with(BACK), "{:?}", handed(&app));
        }

        /// Answers a block's lease request on its fresh connection, as the
        /// server would, and hands the answer to the client.
        #[cfg(unix)]
        fn grant(app: &mut App, inbox: &Inbox<Input>, far: &UnixStream, asked: &[Message]) {
            let req = asked
                .iter()
                .find_map(|m| match m {
                    Message::AcquireLease { req, .. } => Some(*req),
                    _ => None,
                })
                .expect("the lease asked for");
            let mut server = Conn::new(far.try_clone().expect("clone"));
            server
                .send(&Message::Done { req, created: None })
                .expect("done");
            loop {
                if let input @ Input::Pane(..) =
                    inbox.recv_timeout(Duration::from_secs(5)).expect("answer")
                {
                    return app.take(input);
                }
            }
        }

        /// Keys for A, a move of the focus to B, then keys for B, all typed
        /// while every client moves onto UDP: once it has, each block asks
        /// for its lease again; A gets its keys once it holds it, then gives
        /// it up, and B gets its keys once its lease is held, each exactly
        /// once; nothing went to the old connections.
        #[cfg(unix)]
        #[test]
        fn typing_and_focus_during_a_move_reach_their_blocks_once_it_is_done() {
            let (mut app, inbox, [_control, a_old, b_old]) = app(None);
            sent(&a_old); // A's lease and the like, before the move.
            app.standby.moving = Moving::Taking(Taking::default());
            app.typed(input(b"for-a"));
            app.typed(Action::Focus(Dir::Right));
            app.typed(input(b"for-b"));
            assert_eq!(app.focus, block(1), "the focus moves once the move is done");

            let (back, _control, a_new, b_new) = back(takeover(1));
            app.take(Input::Moved(Ok(back)));
            assert!(typed_in(&sent(&a_old)).is_empty() && typed_in(&sent(&b_old)).is_empty());
            let asked = sent(&a_new);
            assert!(typed_in(&asked).is_empty(), "not before A holds the lease");
            grant(&mut app, &inbox, &a_new, &asked);
            let at_a = sent(&a_new);
            assert_eq!(typed_in(&at_a), [b"for-a".to_vec()]);
            assert!(
                at_a.iter()
                    .any(|m| matches!(m, Message::ReleaseLease { .. }))
            );
            let at_b = sent(&b_new);
            assert!(typed_in(&at_b).is_empty(), "not before B holds the lease");
            grant(&mut app, &inbox, &b_new, &at_b);
            assert_eq!(typed_in(&sent(&b_new)), [b"for-b".to_vec()]);
            assert_eq!(app.focus, block(2));
        }

        /// The lease asked for on `asked`'s connection.
        #[cfg(unix)]
        fn lease_asked(asked: &[Message]) -> Option<u64> {
            asked.iter().find_map(|m| match m {
                Message::AcquireLease { req, .. } => Some(*req),
                _ => None,
            })
        }

        /// A block taken over on a path back asks for its lease again,
        /// as silence may have released it on the server meanwhile; keys
        /// typed until it holds it are kept, not refused by the server.
        #[cfg(unix)]
        #[test]
        fn a_block_taken_over_asks_for_its_lease_again() {
            let (mut app, inbox, [_control, a_old, _b_old]) = app(Some(Box::new(Never)));
            sent(&a_old);
            app.lose(false);
            let (back, _control, a_new, b_new) = back(takeover(1));
            app.take(Input::Rejoined(Ok(back)));
            app.typed(input(b"typed"));
            let asked = sent(&a_new);
            assert!(
                lease_asked(&asked).is_some(),
                "the focused block asks again"
            );
            assert!(typed_in(&asked).is_empty(), "not before it holds the lease");
            assert!(
                lease_asked(&sent(&b_new)).is_none(),
                "not a block out of focus"
            );
            grant(&mut app, &inbox, &a_new, &asked);
            assert_eq!(typed_in(&sent(&a_new)), [b"typed".to_vec()]);
        }

        /// A program's clipboard read is denied at once: the TUI has no
        /// policy to opt in with (C54, handoff D309).
        #[cfg(unix)]
        #[test]
        fn a_clipboard_read_is_denied_with_an_empty_answer() {
            let (mut app, _inbox, [_control, a_far, _b_far]) = app(Some(Box::new(Never)));
            sent(&a_far);
            let a = block(1);
            let pane = app.panes.get_mut(&a).expect("A");
            pane.take(
                a,
                Message::ClipboardRead {
                    block: a,
                    selection: rusty_mux_core::Selection::Primary,
                },
            )
            .expect("taken");
            let replies = sent(&a_far);
            assert!(
                replies.iter().any(|m| matches!(
                    m,
                    Message::ClipboardReply {
                        block,
                        selection: rusty_mux_core::Selection::Primary,
                        data: None,
                        ..
                    } if *block == a
                )),
                "{replies:?}"
            );
        }

        /// Whether `messages` give a lease back.
        #[cfg(unix)]
        fn released(messages: &[Message]) -> bool {
            messages
                .iter()
                .any(|m| matches!(m, Message::ReleaseLease { .. }))
        }

        /// A's lease, kept by the server through a short loss, is given
        /// back once the focus moved to B while the path was down; B's keys
        /// wait for B's own lease.
        #[cfg(unix)]
        #[test]
        fn a_lease_left_out_of_focus_through_a_loss_is_given_back() {
            let (mut app, inbox, [_control, a_old, _b_old]) = app(Some(Box::new(Never)));
            sent(&a_old);
            app.lose(false);
            app.typed(Action::Focus(Dir::Right));
            let (back, _control, a_new, b_new) = back(takeover(1));
            app.take(Input::Rejoined(Ok(back)));
            assert_eq!(app.focus, block(2));
            app.typed(input(b"for-b"));
            let at_a = sent(&a_new);
            assert!(released(&at_a), "A's lease is given back");
            assert!(lease_asked(&at_a).is_none() && typed_in(&at_a).is_empty());
            let at_b = sent(&b_new);
            assert!(typed_in(&at_b).is_empty(), "not before B holds the lease");
            grant(&mut app, &inbox, &b_new, &at_b);
            assert_eq!(typed_in(&sent(&b_new)), [b"for-b".to_vec()]);
        }

        /// Giving back a lease the client no longer holds (released by
        /// silence, or taken by another client) is refused by the server,
        /// which leaves any other holder be; the client asks once only.
        #[cfg(unix)]
        #[test]
        fn a_refused_give_back_is_not_repeated() {
            let (mut app, inbox, [_control, a_old, _b_old]) = app(Some(Box::new(Never)));
            sent(&a_old);
            app.lose(false);
            app.typed(Action::Focus(Dir::Right));
            let (back, _control, a_new, _b_new) = back(takeover(1));
            app.take(Input::Rejoined(Ok(back)));
            let req = sent(&a_new)
                .iter()
                .find_map(|m| match m {
                    Message::ReleaseLease { req, .. } => Some(*req),
                    _ => None,
                })
                .expect("A's lease given back");
            let mut server = Conn::new(a_new.try_clone().expect("clone"));
            server
                .send(&Message::Failed {
                    req,
                    reason: "no lease".into(),
                    code: None,
                })
                .expect("failed");
            loop {
                if let input @ Input::Pane(..) =
                    inbox.recv_timeout(Duration::from_secs(5)).expect("answer")
                {
                    break app.take(input);
                }
            }
            app.typed(Action::Focus(Dir::Right));
            assert!(!released(&sent(&a_new)), "given back once");
            assert!(app.ended.is_none());
        }

        /// A lease taken by another client while the path was away is
        /// refused on the takeover: the keys kept for it are dropped, never
        /// sent for the server to refuse.
        #[cfg(unix)]
        #[test]
        fn a_lease_taken_meanwhile_drops_the_keys_kept_for_it() {
            let (mut app, inbox, [_control, a_old, _b_old]) = app(Some(Box::new(Never)));
            sent(&a_old);
            app.lose(false);
            let (back, _control, a_new, _b_new) = back(takeover(1));
            app.take(Input::Rejoined(Ok(back)));
            app.typed(input(b"typed"));
            let req = lease_asked(&sent(&a_new)).expect("the lease asked for");
            let mut server = Conn::new(a_new.try_clone().expect("clone"));
            server
                .send(&Message::Failed {
                    req,
                    reason: "lease held".into(),
                    code: None,
                })
                .expect("failed");
            loop {
                if let input @ Input::Pane(..) =
                    inbox.recv_timeout(Duration::from_secs(5)).expect("answer")
                {
                    break app.take(input);
                }
            }
            app.typed(input(b"more"));
            assert!(typed_in(&sent(&a_new)).is_empty());
            assert!(app.ended.is_none());
        }

        /// A [`Rejoin`] that never brings a path back by itself.
        #[cfg(unix)]
        struct Never;

        #[cfg(unix)]
        impl Rejoin for Never {
            fn fresh(&mut self, _: bool, _: &AtomicBool) -> Result<PathBuf, String> {
                Err("not in this test".into())
            }
            fn listen(&mut self) {}
            fn settle(&mut self) {}
            fn discard(&mut self) {}
            fn datagram(&mut self, _: u16, _: [u8; 8], _: [u8; 32]) -> Result<PathBuf, String> {
                unreachable!("not asked here")
            }
            fn standby(&mut self) -> Result<PathBuf, String> {
                unreachable!("not asked here")
            }
            fn pulses(&self) -> Pulses {
                Pulses::default()
            }
        }

        /// Keys typed during a move that broke after the control client
        /// moved are kept through the lost path and sent once it is back,
        /// which takes the clients over with the control's new takeover;
        /// a focus change typed while it is down comes after them.
        #[cfg(unix)]
        #[test]
        fn keys_typed_during_a_broken_move_reach_their_block_once_the_path_is_back() {
            let (mut app, inbox, [_control, a_old, _b_old]) = app(Some(Box::new(Never)));
            sent(&a_old);
            app.standby.moving = Moving::Taking(Taking::default());
            app.typed(input(b"kept"));
            let new = Takeover {
                token: Uuid::from_bytes([42; 16]),
                ..takeover(1)
            };
            app.take(Input::Moved(Err(Missed::Broken("pane".into(), new))));
            assert!(app.lost.is_some());
            assert_eq!(app.me, Some(new), "recovery asks with the new takeover");
            // Typed while the path is down: after the held keys, not before.
            app.typed(Action::Focus(Dir::Right));
            app.typed(input(b"after"));
            assert_eq!(app.focus, block(1));

            let (back, _control, a_new, b_new) = back(new);
            app.take(Input::Rejoined(Ok(back)));
            assert!(typed_in(&sent(&a_old)).is_empty());
            let asked = sent(&a_new);
            assert!(typed_in(&asked).is_empty(), "not before A holds the lease");
            grant(&mut app, &inbox, &a_new, &asked);
            assert_eq!(typed_in(&sent(&a_new)), [b"kept".to_vec()]);
            let at_b = sent(&b_new);
            assert!(typed_in(&at_b).is_empty(), "not before B holds the lease");
            grant(&mut app, &inbox, &b_new, &at_b);
            assert_eq!(
                typed_in(&sent(&b_new)),
                [b"after".to_vec()],
                "B never gets A's keys"
            );
            assert!(typed_in(&sent(&a_new)).is_empty(), "A's keys went once");
            assert!(app.held.is_empty());
        }

        /// Keys typed into B while its lease is asked for, when a move
        /// starts: not sent on B's old connection, even once the lease is
        /// granted there, but on its new one once it holds the lease.
        #[cfg(unix)]
        #[test]
        fn keys_waiting_on_a_lease_when_a_move_starts_reach_the_block() {
            let (mut app, inbox, [_control, a_old, b_old]) = app(Some(Box::new(Calls::default())));
            sent(&a_old);
            app.typed(Action::Focus(Dir::Right));
            app.typed(input(b"early"));
            let asked = sent(&b_old);
            assert!(typed_in(&asked).is_empty(), "not before B holds the lease");
            app.move_onto(Onto::Standby);
            assert!(matches!(app.standby.moving, Moving::Taking(_)));
            // The lease comes on the old connection while the move is on.
            grant(&mut app, &inbox, &b_old, &asked);
            assert!(typed_in(&sent(&b_old)).is_empty());

            let (back, _control, _a_new, b_new) = back(takeover(1));
            app.take(Input::Moved(Ok(back)));
            let at_b = sent(&b_new);
            assert!(typed_in(&at_b).is_empty(), "not before B holds the lease");
            grant(&mut app, &inbox, &b_new, &at_b);
            assert_eq!(typed_in(&sent(&b_new)), [b"early".to_vec()]);
        }

        /// Keys typed into B while its lease is asked for, when the path is
        /// lost: sent once the path is back and B holds the lease.
        #[cfg(unix)]
        #[test]
        fn keys_waiting_on_a_lease_when_the_path_is_lost_reach_the_block() {
            let (mut app, inbox, [_control, _a_old, b_old]) = app(Some(Box::new(Never)));
            app.typed(Action::Focus(Dir::Right));
            app.typed(input(b"early"));
            sent(&b_old);
            app.lose(false);
            let (back, _control, _a_new, b_new) = back(takeover(1));
            app.take(Input::Rejoined(Ok(back)));
            let at_b = sent(&b_new);
            grant(&mut app, &inbox, &b_new, &at_b);
            assert_eq!(typed_in(&sent(&b_new)), [b"early".to_vec()]);
        }

        /// Keys waiting on B's lease when the path is lost, with B gone
        /// from the focus by the time it is back (another client zoomed A):
        /// dropped, never sent to A.
        #[cfg(unix)]
        #[test]
        fn keys_waiting_on_a_lease_never_reach_another_block() {
            let (mut app, _inbox, [_control, _a_old, b_old]) = app(Some(Box::new(Never)));
            app.typed(Action::Focus(Dir::Right));
            app.typed(input(b"for-b"));
            sent(&b_old);
            app.lose(false);
            let (mut path, _control, a_new, b_new) = back(takeover(1));
            path.layout = Some(Shape {
                layout: Some(Layout::Block(block(1))),
                ..Shape::default()
            });
            app.take(Input::Rejoined(Ok(path)));
            assert_eq!(app.focus, block(1));
            assert!(typed_in(&sent(&a_new)).is_empty(), "not A's keys");
            assert!(typed_in(&sent(&b_new)).is_empty());
            assert!(app.kept.is_none());
        }

        /// Keys for A typed during a move, with A gone from the layout the
        /// move came back with (another client zoomed B): dropped, never
        /// sent to B, even once B holds its lease.
        #[cfg(unix)]
        #[test]
        fn keys_held_during_a_move_never_reach_another_block() {
            let (mut app, inbox, [_control, a_old, _b_old]) = app(None);
            sent(&a_old);
            app.standby.moving = Moving::Taking(Taking::default());
            app.typed(input(b"for-a"));
            let (mut path, _control, a_new, b_new) = back(takeover(1));
            path.layout = Some(Shape {
                layout: Some(Layout::Block(block(2))),
                ..Shape::default()
            });
            app.take(Input::Moved(Ok(path)));
            assert_eq!(app.focus, block(2));
            assert!(typed_in(&sent(&a_new)).is_empty());
            let at_b = sent(&b_new);
            assert!(typed_in(&at_b).is_empty());
            grant(&mut app, &inbox, &b_new, &at_b);
            assert!(typed_in(&sent(&b_new)).is_empty(), "not A's keys");
        }

        /// The same, when the move broke and the path came back by recovery.
        #[cfg(unix)]
        #[test]
        fn keys_held_through_a_broken_move_never_reach_another_block() {
            let (mut app, inbox, [_control, a_old, _b_old]) = app(Some(Box::new(Never)));
            sent(&a_old);
            app.standby.moving = Moving::Taking(Taking::default());
            app.typed(input(b"for-a"));
            app.take(Input::Moved(Err(Missed::Broken(
                "pane".into(),
                takeover(1),
            ))));
            let (mut path, _control, a_new, b_new) = back(takeover(1));
            path.layout = Some(Shape {
                layout: Some(Layout::Block(block(2))),
                ..Shape::default()
            });
            app.take(Input::Rejoined(Ok(path)));
            assert_eq!(app.focus, block(2));
            assert!(typed_in(&sent(&a_new)).is_empty());
            let at_b = sent(&b_new);
            grant(&mut app, &inbox, &b_new, &at_b);
            assert!(typed_in(&sent(&b_new)).is_empty(), "not A's keys");
            assert!(app.held.is_empty());
        }

        /// The `Sync` among `messages`.
        #[cfg(unix)]
        fn sync_in(messages: &[Message]) -> u64 {
            messages
                .iter()
                .find_map(|m| match m {
                    Message::Sync { req } => Some(*req),
                    _ => None,
                })
                .expect("a Sync")
        }

        /// Answers `req` on a block's connection, as the server would once
        /// what came before it is written, and hands it to the client.
        #[cfg(unix)]
        fn answer(app: &mut App, inbox: &Inbox<Input>, far: &UnixStream, req: u64) {
            let mut server = Conn::new(far.try_clone().expect("clone"));
            server
                .send(&Message::Done { req, created: None })
                .expect("done");
            loop {
                if let input @ Input::Pane(..) =
                    inbox.recv_timeout(Duration::from_secs(5)).expect("answer")
                {
                    return app.take(input);
                }
            }
        }

        /// Keys sent on SSH just before a move are written before any
        /// client is taken over: each block's old connection is asked for a
        /// `Sync` after them, and the move is asked for only once every one
        /// is answered; keys typed meanwhile are held.
        #[cfg(unix)]
        #[test]
        fn a_move_waits_for_keys_already_sent_to_be_written() {
            let (mut app, inbox, [_control, a_old, b_old]) = app(Some(Box::new(Calls::default())));
            sent(&a_old);
            app.typed(input(b"sent"));
            app.move_onto(Onto::Standby);
            app.typed(input(b"held"));
            let at_a = sent(&a_old);
            assert_eq!(typed_in(&at_a), [b"sent".to_vec()]);
            assert!(
                matches!(at_a.last(), Some(Message::Sync { .. })),
                "after the keys"
            );
            let at_b = sent(&b_old);

            answer(&mut app, &inbox, &a_old, sync_in(&at_a));
            assert!(
                app.standby.late(Instant::now() + HANDSHAKE),
                "still draining"
            );
            answer(&mut app, &inbox, &b_old, sync_in(&at_b));
            assert!(
                !app.standby.late(Instant::now() + HANDSHAKE),
                "the move is asked for"
            );
            assert!(matches!(app.standby.moving, Moving::Taking(_)));
            assert_eq!(actions(app.standby.held()), [&input(b"held")]);
        }

        /// A move whose blocks never answer is given up once the handshake
        /// time is past: what it held goes on the path in use, and the next
        /// try waits.
        #[cfg(unix)]
        #[test]
        fn a_move_that_cannot_drain_is_given_up_keeping_what_was_typed() {
            let (mut app, _inbox, [_control, a_old, _b_old]) =
                app(Some(Box::new(Calls::default())));
            sent(&a_old);
            app.move_onto(Onto::Standby);
            app.typed(input(b"held"));
            assert!(app.standby.late(Instant::now() + HANDSHAKE));
            app.give_up_move();
            assert!(matches!(app.standby.moving, Moving::Idle));
            assert_eq!(app.standby.tries, 1);
            assert_eq!(typed_in(&sent(&a_old)), [b"held".to_vec()]);
        }

        /// A path lost while a move drains loses it for real, keeping what
        /// the move held for the path brought back.
        #[cfg(unix)]
        #[test]
        fn a_loss_while_a_move_drains_keeps_what_it_held() {
            let (mut app, _inbox, _ends) = app(Some(Box::new(Never)));
            app.move_onto(Onto::Standby);
            app.typed(input(b"held"));
            app.lose(false);
            assert!(app.lost.is_some());
            assert!(matches!(app.standby.moving, Moving::Idle));
            assert_eq!(actions(&app.held), [&input(b"held")]);
        }

        /// Focus to B, keys for B and Ctrl-] d, all held during a move:
        /// once it is done, the detach waits for B's lease so the keys are
        /// sent first, exactly once; nothing typed after it is sent.
        #[cfg(unix)]
        #[test]
        fn a_held_detach_waits_for_keys_waiting_on_a_lease() {
            let (mut app, inbox, [_control, a_old, _b_old]) = app(None);
            sent(&a_old);
            app.standby.moving = Moving::Taking(Taking::default());
            app.typed(Action::Focus(Dir::Right));
            app.typed(input(b"before"));
            app.typed(Action::Detach);
            let (path, _control, _a_new, b_new) = back(takeover(1));
            app.take(Input::Moved(Ok(path)));
            assert!(app.ended.is_none(), "not before B's keys are sent");
            app.typed(input(b"after"));
            let at_b = sent(&b_new);
            assert!(typed_in(&at_b).is_empty());
            grant(&mut app, &inbox, &b_new, &at_b);
            assert_eq!(typed_in(&sent(&b_new)), [b"before".to_vec()]);
            assert!(matches!(app.ended, Some(Ended::Detached)));
        }

        /// A detach waiting on a lease that is refused, or never answered,
        /// still ends: the keys are dropped, as the server would refuse them.
        #[cfg(unix)]
        #[test]
        fn a_detach_waiting_on_a_lease_ends_on_refusal_or_in_time() {
            let (mut app, inbox, [_control, _a_old, b_old]) = app(None);
            app.typed(Action::Focus(Dir::Right));
            app.typed(input(b"before"));
            app.typed(Action::Detach);
            assert!(app.ended.is_none());
            let req = sent(&b_old)
                .iter()
                .find_map(|m| match m {
                    Message::AcquireLease { req, .. } => Some(*req),
                    _ => None,
                })
                .expect("B's lease asked for");
            let mut server = Conn::new(b_old.try_clone().expect("clone"));
            server
                .send(&Message::Failed {
                    req,
                    reason: "held elsewhere".into(),
                    code: None,
                })
                .expect("failed");
            loop {
                if let input @ Input::Pane(..) =
                    inbox.recv_timeout(Duration::from_secs(5)).expect("answer")
                {
                    app.take(input);
                    break;
                }
            }
            assert!(typed_in(&sent(&b_old)).is_empty());
            assert!(matches!(app.ended, Some(Ended::Detached)));

            let (mut late, _inbox, _ends) = super::tests::app(None);
            late.typed(Action::Focus(Dir::Right));
            late.typed(input(b"before"));
            late.typed(Action::Detach);
            late.detach_when_sent(Instant::now());
            assert!(late.ended.is_none());
            late.detach_when_sent(Instant::now() + HANDSHAKE);
            assert!(matches!(late.ended, Some(Ended::Detached)));
        }

        /// A detach waiting on B's lease starts no move, even on an offer
        /// already asked for: B's keys stay where they are, to be sent.
        #[cfg(unix)]
        #[test]
        fn a_detach_waiting_on_a_lease_starts_no_move() {
            let (mut app, inbox, [_control, _a_old, b_old]) = app(Some(Box::new(Calls::default())));
            app.typed(Action::Focus(Dir::Right));
            app.typed(input(b"before"));
            app.typed(Action::Detach);
            app.offered(Some(Onto::Standby));
            assert!(matches!(app.standby.moving, Moving::Idle));
            app.detach_when_sent(Instant::now());
            assert!(app.ended.is_none(), "B's keys are not sent yet");
            let asked = sent(&b_old);
            assert!(!asked.iter().any(|m| matches!(m, Message::Sync { .. })));
            grant(&mut app, &inbox, &b_old, &asked);
            assert_eq!(typed_in(&sent(&b_old)), [b"before".to_vec()]);
            assert!(matches!(app.ended, Some(Ended::Detached)));
        }

        /// A detach waiting on B's lease when the path is lost waits, within
        /// its time, for the path back: B's keys are sent first.
        #[cfg(unix)]
        #[test]
        fn a_detach_waiting_on_a_lease_through_a_loss_sends_the_keys_first() {
            let (mut app, inbox, [_control, _a_old, b_old]) = app(Some(Box::new(Never)));
            app.typed(Action::Focus(Dir::Right));
            app.typed(input(b"before"));
            app.typed(Action::Detach);
            sent(&b_old);
            app.lose(false);
            app.detach_when_sent(Instant::now());
            assert!(app.ended.is_none(), "the keys are kept, not sent");
            let (path, _control, _a_new, b_new) = back(takeover(1));
            app.take(Input::Rejoined(Ok(path)));
            let at_b = sent(&b_new);
            grant(&mut app, &inbox, &b_new, &at_b);
            assert_eq!(typed_in(&sent(&b_new)), [b"before".to_vec()]);
            assert!(matches!(app.ended, Some(Ended::Detached)));
        }

        /// The end of input types what the keymap still holds, then detaches
        /// as by Ctrl-] d: keys waiting on a lease are sent when it is
        /// granted, and a lease never answered ends the client at its time.
        #[cfg(unix)]
        #[test]
        fn the_end_of_input_sends_held_keys_before_the_detach() {
            let (mut app, inbox, [_control, _a_old, b_old]) = app(Some(Box::new(Calls::default())));
            app.keys = Keys::with_keymap(
                rusty_mux_client::keymap::Keymap::from_json(
                    r#"{"binds": [{"keys": "ctrl+g", "action": "list"}]}"#,
                )
                .expect("valid"),
            );
            app.typed(Action::Focus(Dir::Right));
            app.take(Input::Keys(b"\x1b".to_vec()));
            app.take(Input::Keys(Vec::new()));
            assert!(app.ended.is_none(), "B's lease is not granted yet");
            let asked = sent(&b_old);
            grant(&mut app, &inbox, &b_old, &asked);
            assert_eq!(typed_in(&sent(&b_old)), [b"\x1b".to_vec()]);
            assert!(matches!(app.ended, Some(Ended::Detached)));
        }

        /// Keys held through a lost path are taken, with those the end of
        /// input gives, before the detach; a failed attempt ends the client.
        #[cfg(unix)]
        #[test]
        fn the_end_of_input_detaches_behind_what_a_lost_path_held() {
            let asked = Arc::new(Mutex::new(Vec::new()));
            let (mut app, inbox, _ends) = app(Some(Box::new(Keeps(asked.clone()))));
            app.keys = Keys::with_keymap(
                rusty_mux_client::keymap::Keymap::from_json(
                    r#"{"binds": [{"keys": "ctrl+g", "action": "list"}]}"#,
                )
                .expect("valid"),
            );
            app.standby.moving = Moving::Taking(Taking::default());
            app.typed(input(b"before"));
            app.take(Input::Moved(Err(Missed::Broken(
                "pane".into(),
                takeover(1),
            ))));
            inbox.recv_timeout(Duration::from_secs(5)).expect("a try");
            app.take(Input::Keys(b"\x1b".to_vec()));
            app.take(Input::Keys(Vec::new()));
            assert!(app.ended.is_none(), "waits for the path");
            assert_eq!(
                actions(&app.held),
                [&input(b"before"), &input(b"\x1b"), &Action::Detach]
            );
            app.take(Input::Rejoined(Err(Missed::Retry("down".into()))));
            assert!(matches!(app.ended, Some(Ended::Detached)));
        }

        #[cfg(unix)]
        #[test]
        fn the_end_of_input_still_ends_when_the_lease_is_never_answered() {
            let (mut app, _inbox, _ends) = app(Some(Box::new(Calls::default())));
            app.keys = Keys::with_keymap(
                rusty_mux_client::keymap::Keymap::from_json(
                    r#"{"binds": [{"keys": "ctrl+g", "action": "list"}]}"#,
                )
                .expect("valid"),
            );
            app.typed(Action::Focus(Dir::Right));
            app.take(Input::Keys(b"\x1b".to_vec()));
            app.take(Input::Keys(Vec::new()));
            assert!(app.ended.is_none());
            app.detach_when_sent(Instant::now() + HANDSHAKE);
            assert!(matches!(app.ended, Some(Ended::Detached)));
        }

        /// A second Ctrl-] d while a detach held through a broken move
        /// waits on its one attempt is ignored: the path still comes back
        /// to detach the moved clients there.
        #[cfg(unix)]
        #[test]
        fn a_second_detach_waits_for_the_one_held_through_a_broken_move() {
            let asked = Arc::new(Mutex::new(Vec::new()));
            let (mut app, inbox, _ends) = app(Some(Box::new(Keeps(asked.clone()))));
            app.standby.moving = Moving::Taking(Taking::default());
            app.typed(Action::Detach);
            app.take(Input::Moved(Err(Missed::Broken(
                "pane".into(),
                takeover(1),
            ))));
            inbox.recv_timeout(Duration::from_secs(5)).expect("a try");
            app.typed(Action::Detach);
            app.typed(input(b"x"));
            assert!(app.ended.is_none(), "still waiting on the attempt");
            assert_eq!(actions(&app.held), [&Action::Detach]);
            assert!(
                inbox.recv_timeout(Duration::from_millis(300)).is_err(),
                "no second attempt"
            );
            assert_eq!(asked.lock().expect("lock").len(), 1);
        }

        /// A [`Rejoin`] that records whether each fresh path was to try the
        /// forward in use, and brings none back.
        #[cfg(unix)]
        struct Keeps(Arc<Mutex<Vec<bool>>>);

        #[cfg(unix)]
        impl Rejoin for Keeps {
            fn fresh(&mut self, keep: bool, _: &AtomicBool) -> Result<PathBuf, String> {
                self.0.lock().expect("lock").push(keep);
                Err("not in this test".into())
            }
            fn listen(&mut self) {}
            fn settle(&mut self) {}
            fn discard(&mut self) {}
            fn datagram(&mut self, _: u16, _: [u8; 8], _: [u8; 32]) -> Result<PathBuf, String> {
                unreachable!("not asked here")
            }
            fn standby(&mut self) -> Result<PathBuf, String> {
                unreachable!("not asked here")
            }
            fn pulses(&self) -> Pulses {
                Pulses::default()
            }
        }

        /// A move that broke after the control client moved leaves the SSH
        /// forward sound: it is tried first, and a new login only after
        /// that fails. A plain loss goes straight to a new login.
        #[cfg(unix)]
        #[test]
        fn a_broken_move_tries_the_forward_in_use_once_before_a_new_login() {
            let asked = Arc::new(Mutex::new(Vec::new()));
            let (mut app, inbox, _ends) = app(Some(Box::new(Keeps(asked.clone()))));
            app.standby.moving = Moving::Taking(Taking::default());
            app.take(Input::Moved(Err(Missed::Broken(
                "pane".into(),
                takeover(1),
            ))));
            let failed = inbox
                .recv_timeout(Duration::from_secs(5))
                .expect("first try");
            app.take(failed);
            app.lost.as_mut().expect("lost").retry = Some(Instant::now());
            app.beat();
            inbox
                .recv_timeout(Duration::from_secs(5))
                .expect("second try");
            assert_eq!(*asked.lock().expect("lock"), [true, false]);

            let plain = Arc::new(Mutex::new(Vec::new()));
            let (mut other, inbox, _ends) = super::tests::app(Some(Box::new(Keeps(plain.clone()))));
            other.lose(false);
            inbox.recv_timeout(Duration::from_secs(5)).expect("a try");
            assert_eq!(*plain.lock().expect("lock"), [false]);
        }

        /// Ctrl-] d during a move waits for it, so the clients it took over
        /// are detached on their new connections rather than orphaned; with
        /// the path lost after a broken move, the client stops at once.
        #[cfg(unix)]
        #[test]
        fn a_detach_during_a_move_is_taken_on_the_path_the_clients_end_up_on() {
            let (mut app, _inbox, _ends) = app(None);
            app.standby.moving = Moving::Taking(Taking::default());
            app.typed(Action::Detach);
            assert!(app.ended.is_none(), "held until the move is over");
            let (back, _control, _a_new, _b_new) = back(takeover(1));
            app.take(Input::Moved(Ok(back)));
            assert!(matches!(app.ended, Some(Ended::Detached)));
            assert_eq!(
                app.joined, 1,
                "on the new path, whose panes are detached on exit"
            );

            // Broken after the control moved: the path is asked back on the
            // forward in use, to detach there; brought back, it detaches.
            let asked = Arc::new(Mutex::new(Vec::new()));
            let (mut lost, inbox, _ends) = super::tests::app(Some(Box::new(Keeps(asked.clone()))));
            lost.standby.moving = Moving::Taking(Taking::default());
            lost.typed(Action::Detach);
            lost.take(Input::Moved(Err(Missed::Broken(
                "pane".into(),
                takeover(1),
            ))));
            assert!(lost.ended.is_none() && lost.lost.is_some());
            inbox.recv_timeout(Duration::from_secs(5)).expect("a try");
            assert_eq!(*asked.lock().expect("lock"), [true]);
            let (path, _control, _a_new, _b_new) = super::tests::back(takeover(1));
            lost.take(Input::Rejoined(Ok(path)));
            assert!(matches!(lost.ended, Some(Ended::Detached)));
            assert_eq!(lost.joined, 1, "on the path brought back");

            // If that one attempt fails, the client stops anyway.
            let (mut gone, _inbox, _ends) = super::tests::app(Some(Box::new(Never)));
            gone.standby.moving = Moving::Taking(Taking::default());
            gone.typed(Action::Detach);
            gone.take(Input::Moved(Err(Missed::Broken(
                "pane".into(),
                takeover(1),
            ))));
            gone.take(Input::Rejoined(Err(Missed::Retry("down".into()))));
            assert!(matches!(gone.ended, Some(Ended::Detached)));
        }

        /// Keys typed after Ctrl-] d during a move are meant for the local
        /// shell the client returns to: never sent, whether the move goes
        /// through or not.
        #[cfg(unix)]
        #[test]
        fn keys_typed_after_a_detach_during_a_move_are_not_sent() {
            let (mut app, inbox, [_control, a_old, _b_old]) = app(None);
            sent(&a_old);
            app.standby.moving = Moving::Taking(Taking::default());
            app.typed(input(b"before"));
            app.typed(Action::Detach);
            app.typed(input(b"after"));
            let (back, _control, a_new, _b_new) = back(takeover(1));
            app.take(Input::Moved(Ok(back)));
            let asked = sent(&a_new);
            assert!(app.ended.is_none(), "the detach waits for the lease");
            grant(&mut app, &inbox, &a_new, &asked);
            assert_eq!(typed_in(&sent(&a_new)), [b"before".to_vec()]);
            assert!(matches!(app.ended, Some(Ended::Detached)));

            let (mut stay, _inbox, [_control, a_old, _b_old]) = super::tests::app(None);
            sent(&a_old);
            stay.standby.moving = Moving::Taking(Taking::default());
            stay.typed(Action::Detach);
            stay.typed(input(b"after"));
            stay.take(Input::Moved(Err(Missed::Retry("no".into()))));
            assert!(typed_in(&sent(&a_old)).is_empty());
            assert!(matches!(stay.ended, Some(Ended::Detached)));
        }

        /// A [`Rejoin`] whose UDP path is the socket given.
        #[cfg(unix)]
        struct Udp(PathBuf);

        #[cfg(unix)]
        impl Rejoin for Udp {
            fn fresh(&mut self, _: bool, _: &AtomicBool) -> Result<PathBuf, String> {
                unreachable!("not asked here")
            }
            fn listen(&mut self) {}
            fn settle(&mut self) {}
            fn discard(&mut self) {}
            fn datagram(&mut self, _: u16, _: [u8; 8], _: [u8; 32]) -> Result<PathBuf, String> {
                Ok(self.0.clone())
            }
            fn standby(&mut self) -> Result<PathBuf, String> {
                unreachable!("not asked here")
            }
            fn pulses(&self) -> Pulses {
                Pulses::default()
            }
        }

        #[cfg(unix)]
        #[test]
        fn a_failed_move_onto_udp_at_start_says_the_client_is_back_on_ssh() {
            let me = takeover(1);
            // The probe answered, but the handoff over UDP fails.
            let udp = scripted(|listener| drop(listener.accept().expect("accept")));
            let ssh = scripted(move |listener| {
                let _back = welcome(listener, me);
                std::thread::sleep(Duration::from_millis(200));
            });
            let (near, far) = UnixStream::pair().expect("pair");
            std::thread::spawn(move || {
                let mut server = Conn::new(far);
                let Message::OpenDatagram { req } = server.recv().expect("ask") else {
                    panic!("expected OpenDatagram");
                };
                let key = rusty_mux_proto::DatagramKey([5; 32]);
                server
                    .send(&Message::Datagram {
                        req,
                        port: 1,
                        id: [6; 8],
                        key,
                    })
                    .expect("offer");
            });
            let mut conn = Conn::new(near);
            let upgraded = upgrade(&mut Udp(udp), &ssh, &mut conn, me, 1);
            assert!(
                matches!(upgraded, Ok(Upgraded::Ssh(_))),
                "asked again later"
            );
        }

        #[test]
        fn a_move_onto_standby_is_listened_to_before_the_main_loop_hears() {
            let mut calls = Calls::default();
            let path = calls.standby();
            let back = bring_back(&mut calls, path, |_| Ok(()));
            assert!(back.is_ok());
            assert_eq!(calls.0, ["standby", "listen"]);
        }
    }
}

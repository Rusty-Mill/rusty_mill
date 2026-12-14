//! Port forwards from the client's side (C81): listens on loopback ports
//! and tunnels each connection to a loopback port of the server's host,
//! over a connection that is attached to the block and holds its input
//! lease. Blocking and std only, so `rusty-mux-ctl` and the GUI share it
//! and nothing here needs an async runtime.
//!
//! Credit mirrors the server's: at most [`FORWARD_WINDOW`] bytes of a
//! forward's data are unacknowledged in each direction, and a chunk is at
//! most [`FORWARD_CHUNK`] bytes.

use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::{self, Scope};
use std::time::{Duration, Instant};

use rusty_mux_core::{BlockId, Event};
use rusty_mux_proto::{FORWARD_CHUNK, FORWARD_WINDOW, Message, decode, encode};

/// How long the server may take to accept a forward.
const OPEN_WAIT: Duration = Duration::from_secs(10);
/// Forwards open or opening at once; the server's per-connection cap.
/// Past it a local connection is closed before it costs a thread.
const MAX_FORWARDS: usize = 16;
/// Frames from the server held for one forward, as well as bytes: a peer
/// sending one byte a frame cannot make the queue cost more than this.
const MAX_HELD_FRAMES: usize = 1024;
/// How long any wait goes before it looks at the stop and end flags again.
const SLICE: Duration = Duration::from_millis(50);

/// A port to listen on and the server's port it leads to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Spec {
    /// The loopback port to listen on; `None` for any free port (never the
    /// remote's number: on one host the server would dial back into it).
    pub local: Option<u16>,
    pub remote: u16,
}

/// A port being listened on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bound {
    pub local: u16,
    pub remote: u16,
}

/// Why [`run`] returned.
#[derive(Debug)]
pub enum Ended {
    /// The caller's stop said so.
    Stopped,
    /// The block closed.
    BlockClosed,
    /// The connection to the server failed or ended.
    Lost(io::Error),
}

/// A forward the server ended with a reason (its dial was refused, say).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused {
    /// The server's port the forward led to.
    pub remote: u16,
    pub reason: String,
}

/// One tunnelled connection, as the reader thread sees it.
struct Fwd {
    /// The server's port this forward leads to.
    remote: u16,
    /// Bytes for the local socket.
    to_local: Sender<Vec<u8>>,
    /// Bytes the server will still take.
    credit: Mutex<usize>,
    credited: Condvar,
    /// Bytes from the server not yet written to the local socket.
    held: AtomicUsize,
    /// Frames of those bytes.
    frames: AtomicUsize,
    /// False once the forward is closed, from either side.
    open: AtomicBool,
}

impl Fwd {
    fn new(remote: u16, to_local: Sender<Vec<u8>>) -> Self {
        Self {
            remote,
            to_local,
            credit: Mutex::new(FORWARD_WINDOW),
            credited: Condvar::new(),
            held: AtomicUsize::new(0),
            frames: AtomicUsize::new(0),
            open: AtomicBool::new(true),
        }
    }

    fn is_open(&self) -> bool {
        self.open.load(Ordering::SeqCst)
    }

    /// Reserves room for a frame of `n` bytes from the server, unless it is
    /// a chunk the server may not send or takes more than its window of
    /// bytes or [`MAX_HELD_FRAMES`] of frames. Never waits: the shared
    /// reader must not stall on one slow local reader.
    fn admit(&self, n: usize) -> bool {
        n != 0
            && n <= FORWARD_CHUNK
            && self.frames.fetch_add(1, Ordering::SeqCst) < MAX_HELD_FRAMES
            && self.held.fetch_add(n, Ordering::SeqCst) + n <= FORWARD_WINDOW
    }

    /// Gives back the reservation of a frame of `n` bytes.
    fn release(&self, n: usize) {
        self.held.fetch_sub(n, Ordering::SeqCst);
        self.frames.fetch_sub(1, Ordering::SeqCst);
    }

    /// Gives back everything still queued for the local socket.
    fn drain(&self, queued: &Receiver<Vec<u8>>) {
        while let Ok(data) = queued.try_recv() {
            self.release(data.len());
        }
    }

    /// Adds the credit of an acknowledgment, unless it acknowledges more
    /// than was sent.
    fn credit(&self, n: usize) -> bool {
        let mut credit = lock(&self.credit);
        if n == 0 || *credit + n > FORWARD_WINDOW {
            return false;
        }
        *credit += n;
        self.credited.notify_all();
        true
    }
}

/// Holds one of the [`MAX_FORWARDS`] places until dropped.
struct Slot<'a>(&'a AtomicUsize);

impl Drop for Slot<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// What the threads of one [`run`] share.
struct Shared<W> {
    block: BlockId,
    wr: Mutex<W>,
    forwards: Mutex<HashMap<u64, Arc<Fwd>>>,
    /// Requests waiting for their answer.
    asked: Mutex<HashMap<u64, Sender<Result<(), String>>>>,
    next: AtomicU64,
    /// Tunnels that hold a place.
    live: AtomicUsize,
    ended: Mutex<Option<Ended>>,
    /// Told of each forward the server ended with a reason.
    refused: Box<dyn Fn(Refused) + Send + Sync>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    // A thread that panicked holds nothing a later one can't use.
    m.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl<W: Write> Shared<W> {
    fn over(&self) -> bool {
        lock(&self.ended).is_some()
    }

    /// Ends the run with `why`, the first time only, and wakes every wait.
    fn end(&self, why: Ended) {
        lock(&self.ended).get_or_insert(why);
        let all: Vec<_> = lock(&self.forwards).values().cloned().collect();
        for fwd in all {
            fwd.credited.notify_all();
        }
    }

    fn find(&self, id: u64) -> Option<Arc<Fwd>> {
        lock(&self.forwards).get(&id).cloned()
    }

    /// Takes forward `id` out and wakes what waits on it; false if it was
    /// not open. The map lock is released before anything else is touched.
    fn retire(&self, id: u64) -> bool {
        let Some(fwd) = lock(&self.forwards).remove(&id) else {
            return false;
        };
        fwd.open.store(false, Ordering::SeqCst);
        fwd.credited.notify_all();
        true
    }

    /// Ends forward `id` from this side, telling the server if it was open.
    fn close(&self, id: u64, reason: Option<String>) {
        if self.retire(id) {
            self.say(&Message::CloseForward { id, reason });
        }
    }

    fn send(&self, message: &Message) -> io::Result<()> {
        let frame = encode(message).map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
        let mut wr = lock(&self.wr);
        let mut rest = frame.as_slice();
        while !rest.is_empty() {
            match wr.write(rest) {
                Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
                Ok(n) => rest = &rest[n..],
                Err(e) if is_wait(&e) => {
                    if self.over() {
                        return Err(io::ErrorKind::Interrupted.into());
                    }
                }
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    /// Sends a message, ending the run if the connection fails.
    fn say(&self, message: &Message) {
        if let Err(e) = self.send(message) {
            self.end(Ended::Lost(e));
        }
    }

    fn id(&self) -> u64 {
        self.next.fetch_add(1, Ordering::Relaxed)
    }
}

fn is_wait(e: &io::Error) -> bool {
    matches!(
        e.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut | io::ErrorKind::Interrupted
    )
}

/// Listens for each of `specs` and tunnels what connects, until `stopped`
/// says so, the block closes or the connection ends. `rd` and `wr` are the
/// two ends of a connection that has attached to `block` and holds its
/// input lease, with `pending` the bytes already read past the last frame.
/// Reads and writes may time out and are retried; `rd` must time out, or
/// its thread cannot notice the end. `bound` is told each
/// port as it is listened on, before any connection is taken.
pub fn run<R, W>(
    mut rd: R,
    wr: W,
    pending: Vec<u8>,
    block: BlockId,
    specs: &[Spec],
    stopped: &(dyn Fn() -> bool + Sync),
    bound: &mut dyn FnMut(Bound),
) -> io::Result<Ended>
where
    R: Read + Send,
    W: Write + Send,
{
    let mut listeners = Vec::new();
    for spec in specs {
        let listener = listen(spec.local, spec.remote)?;
        listener.set_nonblocking(true)?;
        let local = listener.local_addr()?.port();
        bound(Bound {
            local,
            remote: spec.remote,
        });
        listeners.push((listener, spec.remote));
    }
    let shared = Shared {
        block,
        wr: Mutex::new(wr),
        forwards: Mutex::new(HashMap::new()),
        asked: Mutex::new(HashMap::new()),
        next: AtomicU64::new(1),
        live: AtomicUsize::new(0),
        ended: Mutex::new(None),
        refused: Box::new(|_| {}),
    };
    thread::scope(|scope| {
        scope.spawn(|| read_frames(&shared, &mut rd, pending));
        for (listener, remote) in &listeners {
            scope.spawn(|| accept(scope, &shared, listener, *remote));
        }
        while !shared.over() {
            if stopped() {
                shared.end(Ended::Stopped);
            }
            thread::sleep(SLICE);
        }
    });
    let ended = lock(&shared.ended).take();
    Ok(ended.unwrap_or(Ended::Stopped))
}

/// A wish for a port to listen on, made to [`run_fed`] while it runs.
pub struct Want {
    pub spec: Spec,
    /// Told the port listened on, or why it could not be.
    pub answer: Sender<io::Result<Bound>>,
}

/// As [`run`], for a connection another reader owns (the GUI's pane): that
/// reader passes the block's [`Message`]s that concern forwards (data,
/// acknowledgments, closes, answers numbered from `first_req` on, and
/// `BlockClosed`) as `frames`, `wr` writes to the same connection, and
/// ports to listen on arrive as `wants` while it runs. `first_req` keeps
/// this run's request numbers apart from the owner's. Ends when `stopped`
/// says so, the block closes or `frames` ends. `refused` hears of each
/// forward the server ends with a reason, such as a dial nothing answered.
pub fn run_fed<W>(
    block: BlockId,
    first_req: u64,
    frames: Receiver<Message>,
    wants: &Receiver<Want>,
    wr: W,
    stopped: &(dyn Fn() -> bool + Sync),
    refused: Box<dyn Fn(Refused) + Send + Sync>,
) -> Ended
where
    W: Write + Send,
{
    let shared = Shared {
        block,
        wr: Mutex::new(wr),
        forwards: Mutex::new(HashMap::new()),
        asked: Mutex::new(HashMap::new()),
        next: AtomicU64::new(first_req),
        live: AtomicUsize::new(0),
        ended: Mutex::new(None),
        refused,
    };
    let fed = &shared;
    thread::scope(|scope| {
        scope.spawn(move || {
            while !fed.over() {
                match frames.recv_timeout(SLICE) {
                    Ok(message) => dispatch(fed, message),
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => {
                        fed.end(Ended::Lost(io::ErrorKind::UnexpectedEof.into()));
                    }
                }
            }
        });
        while !shared.over() {
            if stopped() {
                shared.end(Ended::Stopped);
                break;
            }
            let Ok(want) = wants.recv_timeout(SLICE) else {
                continue;
            };
            let bound = listen(want.spec.local, want.spec.remote).and_then(|listener| {
                listener.set_nonblocking(true)?;
                let local = listener.local_addr()?.port();
                Ok((listener, local))
            });
            match bound {
                Ok((listener, local)) => {
                    let remote = want.spec.remote;
                    // Told before it serves: a wish nobody waits for any
                    // more (it timed out) leaves no listener behind.
                    if want.answer.send(Ok(Bound { local, remote })).is_ok() {
                        scope.spawn(move || accept(scope, fed, &listener, remote));
                    }
                }
                Err(e) => {
                    let _ = want.answer.send(Err(e));
                }
            }
        }
    });
    let ended = lock(&shared.ended).take();
    ended.unwrap_or(Ended::Stopped)
}

/// Binds `local`, or any free port other than `remote`: with client and
/// server on one host the server's dial would reach a listener on the
/// remote's number again (D1090).
fn listen(local: Option<u16>, remote: u16) -> io::Result<TcpListener> {
    let on = |port| TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, port)));
    if let Some(port) = local {
        return on(port);
    }
    // The allocator may hand back `remote`; a few draws find another.
    for _ in 0..16 {
        let listener = on(0)?;
        if listener.local_addr()?.port() != remote {
            return Ok(listener);
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AddrInUse,
        "no free local port other than the remote's",
    ))
}

/// Decodes what the server sends and hands each frame to whom it is for.
fn read_frames<W: Write>(shared: &Shared<W>, rd: &mut impl Read, mut buf: Vec<u8>) {
    let mut chunk = vec![0u8; 64 << 10];
    while !shared.over() {
        loop {
            match decode(&buf) {
                Ok(Some((message, used))) => {
                    buf.drain(..used);
                    dispatch(shared, message);
                }
                Ok(None) => break,
                Err(e) => {
                    return shared.end(Ended::Lost(io::Error::new(io::ErrorKind::InvalidData, e)));
                }
            }
        }
        match rd.read(&mut chunk) {
            Ok(0) => return shared.end(Ended::Lost(io::ErrorKind::UnexpectedEof.into())),
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
            Err(e) if is_wait(&e) => {}
            Err(e) => return shared.end(Ended::Lost(e)),
        }
    }
}

fn dispatch<W: Write>(shared: &Shared<W>, message: Message) {
    let answer = |req, result| {
        if let Some(asker) = lock(&shared.asked).remove(&req) {
            // The asker gave up: nothing waits.
            let _ = asker.send(result);
        }
    };
    match message {
        Message::Done { req, .. } => answer(req, Ok(())),
        Message::Failed { req, reason, .. } => answer(req, Err(reason)),
        Message::ForwardData { id, data } => {
            let Some(fwd) = shared.find(id) else { return };
            if fwd.admit(data.len()) {
                // The local side is gone: its close follows.
                let _ = fwd.to_local.send(data);
            } else {
                shared.close(id, Some("forward data out of bounds".into()));
            }
        }
        Message::ForwardAck { id, n } => {
            let Some(fwd) = shared.find(id) else { return };
            if !fwd.credit(n as usize) {
                shared.close(id, Some("forward acknowledgment out of bounds".into()));
            }
        }
        Message::CloseForward { id, reason } => {
            let remote = shared.find(id).map(|fwd| fwd.remote);
            if shared.retire(id)
                && let (Some(remote), Some(reason)) = (remote, reason)
            {
                (shared.refused)(Refused { remote, reason });
            }
        }
        Message::Event {
            event: Event::BlockClosed { block },
            ..
        } if block == shared.block => shared.end(Ended::BlockClosed),
        _ => {}
    }
}

/// Takes the connections to one local port.
fn accept<'scope, 'env, W: Write + Send>(
    scope: &'scope Scope<'scope, 'env>,
    shared: &'env Shared<W>,
    listener: &TcpListener,
    remote: u16,
) {
    while !shared.over() {
        match listener.accept() {
            Ok((local, _)) => {
                // Dropping `local` refuses a connection past the cap.
                if shared.live.fetch_add(1, Ordering::SeqCst) >= MAX_FORWARDS {
                    shared.live.fetch_sub(1, Ordering::SeqCst);
                    continue;
                }
                scope.spawn(move || {
                    let _slot = Slot(&shared.live);
                    tunnel(scope, shared, local, remote);
                });
            }
            Err(e) if is_wait(&e) => thread::sleep(SLICE),
            // A connection that fell over before it was taken is not ours.
            Err(e) if e.kind() == io::ErrorKind::ConnectionAborted => {}
            Err(e) => return shared.end(Ended::Lost(e)),
        }
    }
}

/// One accepted connection: asks for a forward, then moves bytes both ways
/// until either side ends.
fn tunnel<'scope, 'env, W: Write + Send>(
    scope: &'scope Scope<'scope, 'env>,
    shared: &'env Shared<W>,
    local: TcpStream,
    remote: u16,
) {
    let Some((id, fwd, from_server)) = open(shared, remote) else {
        return;
    };
    let Ok(writer) = local.try_clone() else {
        return shared.close(id, None);
    };
    let down = fwd.clone();
    scope.spawn(move || downstream(shared, &down, id, writer, from_server));
    upstream(shared, id, &fwd, local);
    shared.close(id, None);
}

/// Asks for a forward to `remote`, waiting for the server's answer.
fn open<W: Write>(shared: &Shared<W>, remote: u16) -> Option<(u64, Arc<Fwd>, Receiver<Vec<u8>>)> {
    let id = shared.id();
    let (to_local, from_server) = channel();
    let fwd = Arc::new(Fwd::new(remote, to_local));
    let (answer, answered) = channel();
    lock(&shared.asked).insert(id, answer);
    lock(&shared.forwards).insert(id, fwd.clone());
    shared.say(&Message::OpenForward {
        req: id,
        block: shared.block,
        port: remote,
        id,
    });
    let deadline = Instant::now() + OPEN_WAIT;
    let accepted = loop {
        match answered.recv_timeout(SLICE) {
            Ok(result) => break result.is_ok(),
            Err(_) if shared.over() || Instant::now() >= deadline => break false,
            Err(_) => {}
        }
    };
    if !accepted {
        lock(&shared.asked).remove(&id);
        shared.close(id, None);
        return None;
    }
    Some((id, fwd, from_server))
}

/// Server to local socket: writes what arrives, then gives the server
/// credit. A write that waits on a slow reader gives up when the forward or
/// the run ends.
fn downstream<W: Write>(
    shared: &Shared<W>,
    fwd: &Fwd,
    id: u64,
    mut local: TcpStream,
    from_server: Receiver<Vec<u8>>,
) {
    let _ = local.set_write_timeout(Some(SLICE));
    let cancelled = || shared.over() || !fwd.is_open();
    // This thread holds the forward, so the sender is never dropped: look
    // at the forward's state between waits.
    while !cancelled() {
        let data = match from_server.recv_timeout(SLICE) {
            Ok(data) => data,
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => break,
        };
        if !write_until(&mut local, &data, &cancelled) {
            break;
        }
        fwd.release(data.len());
        let n = u32::try_from(data.len()).unwrap_or(u32::MAX);
        shared.say(&Message::ForwardAck { id, n });
    }
    // What is still queued was reserved too.
    fwd.drain(&from_server);
    let _ = local.shutdown(Shutdown::Both);
}

/// Writes all of `data`, retrying timeouts until `cancelled`; false if it
/// could not.
fn write_until(to: &mut impl Write, mut data: &[u8], cancelled: &dyn Fn() -> bool) -> bool {
    while !data.is_empty() {
        match to.write(data) {
            Ok(0) => return false,
            Ok(n) => data = &data[n..],
            Err(e) if is_wait(&e) && !cancelled() => {}
            Err(_) => return false,
        }
    }
    true
}

/// Local socket to server: reads as much as the server has credit for.
fn upstream<W: Write>(shared: &Shared<W>, id: u64, fwd: &Fwd, mut local: TcpStream) {
    let _ = local.set_read_timeout(Some(SLICE));
    let mut buf = vec![0u8; FORWARD_CHUNK];
    loop {
        let credit = {
            let mut credit = lock(&fwd.credit);
            while *credit == 0 && !shared.over() && fwd.is_open() {
                credit = fwd
                    .credited
                    .wait_timeout(credit, SLICE)
                    .unwrap_or_else(|p| p.into_inner())
                    .0;
            }
            *credit
        };
        if credit == 0 || shared.over() || !fwd.is_open() {
            return;
        }
        let n = match local.read(&mut buf[..credit.min(FORWARD_CHUNK)]) {
            Ok(0) => return,
            Ok(n) => n,
            Err(e) if is_wait(&e) => continue,
            Err(_) => return,
        };
        *lock(&fwd.credit) -= n;
        shared.say(&Message::ForwardData {
            id,
            data: buf[..n].to_vec(),
        });
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use rusty_uuid::Uuid;
    use std::os::unix::net::UnixStream;
    use std::sync::atomic::AtomicBool;

    const TICK: Duration = Duration::from_millis(20);

    /// The server's end of the connection.
    struct Fake {
        stream: UnixStream,
        buf: Vec<u8>,
    }

    impl Fake {
        /// The next frame, or `None` at a read timeout or the end.
        fn next(&mut self) -> Option<Message> {
            loop {
                if let Some((message, used)) = decode(&self.buf).expect("decode") {
                    self.buf.drain(..used);
                    return Some(message);
                }
                let mut chunk = [0u8; 4096];
                match self.stream.read(&mut chunk) {
                    Ok(0) => return None,
                    Ok(n) => self.buf.extend_from_slice(&chunk[..n]),
                    Err(e) if is_wait(&e) => return None,
                    Err(e) => panic!("{e}"),
                }
            }
        }

        fn send(&mut self, message: &Message) {
            let _ = self.stream.write_all(&encode(message).expect("encode"));
        }
    }

    /// Runs the client against a server that answers each frame with
    /// `handler`, while `test` uses the first port it listens on. Stops
    /// the client when `test` returns, unless it ended already.
    fn with_server<T: Send>(
        handler: impl FnMut(&mut Fake, Message) + Send,
        test: impl FnOnce(u16) -> T + Send,
    ) -> (Ended, T) {
        let (near, far) = UnixStream::pair().expect("pair");
        near.set_read_timeout(Some(TICK)).expect("timeout");
        far.set_read_timeout(Some(TICK)).expect("timeout");
        let stop = AtomicBool::new(false);
        // The server stays until the client has ended.
        let over = AtomicBool::new(false);
        let (port_tx, port_rx) = channel();
        let (ended, tested) = thread::scope(|scope| {
            let (stop, over) = (&stop, &over);
            scope.spawn(move || {
                let mut handler = handler;
                let mut fake = Fake {
                    stream: far,
                    buf: Vec::new(),
                };
                while !over.load(Ordering::SeqCst) {
                    if let Some(message) = fake.next() {
                        handler(&mut fake, message);
                    }
                }
            });
            let tested = scope.spawn(move || {
                let port = port_rx.recv().expect("port");
                let out = test(port);
                stop.store(true, Ordering::SeqCst);
                out
            });
            let ended = run(
                near.try_clone().expect("clone"),
                near,
                Vec::new(),
                BlockId::from_uuid(Uuid::nil()),
                &[Spec {
                    local: Some(0),
                    remote: 9,
                }],
                &|| stop.load(Ordering::SeqCst),
                &mut |bound| port_tx.send(bound.local).expect("test is waiting"),
            )
            .expect("ran");
            over.store(true, Ordering::SeqCst);
            stop.store(true, Ordering::SeqCst);
            (ended, tested.join().expect("test"))
        });
        (ended, tested)
    }

    fn connect(port: u16) -> TcpStream {
        let stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).expect("connect");
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .expect("timeout");
        stream
    }

    /// Accepts every forward and echoes its data.
    fn echo(fake: &mut Fake, message: Message) {
        match message {
            Message::OpenForward { req, .. } => fake.send(&Message::Done { req, created: None }),
            Message::ForwardData { id, data } => {
                let n = data.len() as u32;
                fake.send(&Message::ForwardAck { id, n });
                fake.send(&Message::ForwardData { id, data });
            }
            _ => {}
        }
    }

    /// A fed run: the server's frames reach it through a channel, as from
    /// a pane's reader, and a port asked for while it runs is tunnelled.
    #[test]
    fn a_fed_run_listens_where_asked_and_tunnels() {
        let (near, far) = UnixStream::pair().expect("pair");
        far.set_read_timeout(Some(TICK)).expect("timeout");
        let (frames_tx, frames) = channel();
        let (wants_tx, wants) = channel();
        let stop = AtomicBool::new(false);
        // The server stays until the run has ended.
        let over = AtomicBool::new(false);
        let first = 1 << 40;
        let ended = thread::scope(|scope| {
            // The server: echoes through the frame channel.
            scope.spawn(|| {
                let mut fake = Fake {
                    stream: far,
                    buf: Vec::new(),
                };
                while !over.load(Ordering::SeqCst) {
                    let Some(message) = fake.next() else { continue };
                    match message {
                        Message::OpenForward { req, .. } => {
                            assert!(req >= first, "{req}");
                            let _ = frames_tx.send(Message::Done { req, created: None });
                        }
                        Message::ForwardData { id, data } => {
                            let n = data.len() as u32;
                            let _ = frames_tx.send(Message::ForwardAck { id, n });
                            let _ = frames_tx.send(Message::ForwardData { id, data });
                        }
                        _ => {}
                    }
                }
            });
            scope.spawn(|| {
                let (answer, answered) = channel();
                wants_tx
                    .send(Want {
                        spec: Spec {
                            local: Some(0),
                            remote: 9,
                        },
                        answer,
                    })
                    .expect("run is waiting");
                let bound = answered.recv().expect("answer").expect("bound");
                assert_eq!(bound.remote, 9);
                let mut local = connect(bound.local);
                local.write_all(b"fed").expect("write");
                let mut back = [0u8; 3];
                local.read_exact(&mut back).expect("read");
                assert_eq!(&back, b"fed");
                stop.store(true, Ordering::SeqCst);
            });
            let ended = run_fed(
                BlockId::from_uuid(Uuid::nil()),
                first,
                frames,
                &wants,
                near,
                &|| stop.load(Ordering::SeqCst),
                Box::new(|_| {}),
            );
            over.store(true, Ordering::SeqCst);
            ended
        });
        assert!(matches!(ended, Ended::Stopped), "{ended:?}");
    }

    #[test]
    fn a_local_connection_is_tunnelled_and_echoed_back() {
        let (ended, got) = with_server(echo, |port| {
            let mut local = connect(port);
            local.write_all(b"hello").expect("write");
            let mut back = [0u8; 5];
            local.read_exact(&mut back).expect("read");
            back
        });
        assert_eq!(&got, b"hello");
        assert!(matches!(ended, Ended::Stopped), "{ended:?}");
    }

    #[test]
    fn a_refused_forward_closes_the_local_connection() {
        let refuse = |fake: &mut Fake, message| {
            if let Message::OpenForward { req, .. } = message {
                fake.send(&Message::Failed {
                    req,
                    reason: "no lease".into(),
                    code: None,
                });
            }
        };
        let (_, read) = with_server(refuse, |port| {
            let mut local = connect(port);
            let mut byte = [0u8; 1];
            local.read(&mut byte).expect("closed, not an error")
        });
        assert_eq!(read, 0);
    }

    #[test]
    fn nothing_is_sent_past_the_window_until_the_server_acknowledges() {
        let counted = Arc::new(Mutex::new(0usize));
        let seen = counted.clone();
        let silent = move |fake: &mut Fake, message| match message {
            Message::OpenForward { req, .. } => fake.send(&Message::Done { req, created: None }),
            Message::ForwardData { data, .. } => *lock(&seen) += data.len(),
            _ => {}
        };
        let probe = counted.clone();
        let (_, before) = with_server(silent, move |port| {
            let mut local = connect(port);
            let big = vec![7u8; FORWARD_WINDOW + 64 * 1024];
            // The kernel buffers hold the rest while the client waits.
            local.set_nonblocking(true).expect("nonblocking");
            let mut sent = 0;
            while sent < big.len() {
                match local.write(&big[sent..]) {
                    Ok(n) => sent += n,
                    Err(e) if is_wait(&e) => break,
                    Err(e) => panic!("{e}"),
                }
            }
            thread::sleep(Duration::from_millis(500));
            *lock(&probe)
        });
        assert_eq!(before, FORWARD_WINDOW, "exactly the window, then it waits");
    }

    #[test]
    fn credit_returned_lets_more_through() {
        let counted = Arc::new(Mutex::new(0usize));
        let seen = counted.clone();
        let acking = move |fake: &mut Fake, message| match message {
            Message::OpenForward { req, .. } => fake.send(&Message::Done { req, created: None }),
            Message::ForwardData { id, data } => {
                *lock(&seen) += data.len();
                fake.send(&Message::ForwardAck {
                    id,
                    n: data.len() as u32,
                });
            }
            _ => {}
        };
        let probe = counted.clone();
        let total = FORWARD_WINDOW * 2;
        let (_, got) = with_server(acking, move |port| {
            let mut local = connect(port);
            local.write_all(&vec![1u8; total]).expect("write");
            let deadline = Instant::now() + Duration::from_secs(10);
            while *lock(&probe) < total && Instant::now() < deadline {
                thread::sleep(TICK);
            }
            *lock(&probe)
        });
        assert_eq!(got, total);
    }

    #[test]
    fn the_server_closing_a_forward_closes_the_local_connection() {
        let close = |fake: &mut Fake, message| {
            if let Message::OpenForward { req, id, .. } = message {
                fake.send(&Message::Done { req, created: None });
                fake.send(&Message::CloseForward {
                    id,
                    reason: Some("refused".into()),
                });
            }
        };
        let (_, read) = with_server(close, |port| {
            let mut local = connect(port);
            let mut byte = [0u8; 1];
            local.read(&mut byte).unwrap_or(0)
        });
        assert_eq!(read, 0);
    }

    #[test]
    fn the_block_closing_ends_the_run() {
        let (ended, ()) = with_server(
            |fake, message| {
                if let Message::OpenForward { req, .. } = message {
                    fake.send(&Message::Done { req, created: None });
                    fake.send(&Message::Event {
                        seq: None,
                        event: Event::BlockClosed {
                            block: BlockId::from_uuid(Uuid::nil()),
                        },
                    });
                }
            },
            |port| {
                let mut local = connect(port);
                let mut byte = [0u8; 1];
                // Closed by the end of the run.
                let _ = local.read(&mut byte);
            },
        );
        assert!(matches!(ended, Ended::BlockClosed), "{ended:?}");
    }

    #[test]
    fn a_lost_connection_ends_the_run() {
        let (near, far) = UnixStream::pair().expect("pair");
        near.set_read_timeout(Some(TICK)).expect("timeout");
        drop(far);
        let ended = run(
            near.try_clone().expect("clone"),
            near,
            Vec::new(),
            BlockId::from_uuid(Uuid::nil()),
            &[],
            &|| false,
            &mut |_| {},
        )
        .expect("ran");
        assert!(matches!(ended, Ended::Lost(_)), "{ended:?}");
    }

    #[test]
    fn a_port_in_use_is_an_error_before_anything_runs() {
        let taken = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind");
        let port = taken.local_addr().expect("addr").port();
        let (near, _far) = UnixStream::pair().expect("pair");
        let err = run(
            near.try_clone().expect("clone"),
            near,
            Vec::new(),
            BlockId::from_uuid(Uuid::nil()),
            &[Spec {
                local: Some(port),
                remote: 1,
            }],
            &|| false,
            &mut |_| panic!("bound"),
        )
        .expect_err("in use");
        assert_eq!(err.kind(), io::ErrorKind::AddrInUse);
    }

    #[test]
    fn the_remote_number_is_never_taken_by_default_even_when_free() {
        let probe = listen(None, 0).expect("any port");
        let free = probe.local_addr().expect("addr").port();
        drop(probe);
        // Free now: still a different port, so a same-host server's dial
        // cannot reach this listener (D1090).
        let got = listen(None, free).expect("any port");
        assert_ne!(got.local_addr().expect("addr").port(), free);
        // A given LOCAL stays exact.
        let exact = listen(Some(free), 1).expect("exact");
        assert_eq!(exact.local_addr().expect("addr").port(), free);
    }

    #[test]
    fn data_past_the_chunk_or_the_window_is_not_admitted() {
        let (to_local, _from) = channel();
        let fwd = Fwd::new(80, to_local);
        assert!(!fwd.admit(0));
        assert!(!fwd.admit(FORWARD_CHUNK + 1));
        let fwd = Fwd::new(80, channel().0);
        for _ in 0..FORWARD_WINDOW / FORWARD_CHUNK {
            assert!(fwd.admit(FORWARD_CHUNK));
        }
        assert!(!fwd.admit(1), "one byte past the window");
    }

    #[test]
    fn frames_are_bounded_as_well_as_bytes_and_released_when_written_or_dropped() {
        let (to_local, queued) = channel();
        let fwd = Fwd::new(80, to_local);
        for _ in 0..MAX_HELD_FRAMES {
            assert!(fwd.admit(1));
            fwd.to_local.send(vec![0]).expect("queued");
        }
        assert!(!fwd.admit(1), "one frame past the budget, bytes aside");
        // Writing one frees one place.
        let first = queued.recv().expect("frame");
        fwd.release(first.len());
        let fwd2 = Fwd::new(80, channel().0);
        fwd2.frames.store(MAX_HELD_FRAMES - 1, Ordering::SeqCst);
        assert!(fwd2.admit(1));
        // Closing releases what is still queued.
        fwd.frames.store(MAX_HELD_FRAMES - 1, Ordering::SeqCst);
        fwd.drain(&queued);
        assert_eq!(fwd.frames.load(Ordering::SeqCst), 0);
        assert_eq!(fwd.held.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn an_acknowledgment_of_more_than_was_sent_is_refused() {
        let fwd = Fwd::new(80, channel().0);
        assert!(!fwd.credit(1), "nothing is outstanding");
        *lock(&fwd.credit) = FORWARD_WINDOW - 10;
        assert!(!fwd.credit(0));
        assert!(!fwd.credit(11));
        assert!(fwd.credit(10));
        assert_eq!(*lock(&fwd.credit), FORWARD_WINDOW);
    }

    /// A server that accepts a forward and then sends `bad`, recording
    /// whether the client closed it with a reason.
    fn misbehaves(bad: Message) -> (bool, usize) {
        let told = Arc::new(Mutex::new(false));
        let seen = told.clone();
        let handler = move |fake: &mut Fake, message| match message {
            Message::OpenForward { req, id, .. } => {
                fake.send(&Message::Done { req, created: None });
                fake.send(&match &bad {
                    Message::ForwardData { data, .. } => Message::ForwardData {
                        id,
                        data: data.clone(),
                    },
                    Message::ForwardAck { n, .. } => Message::ForwardAck { id, n: *n },
                    other => unreachable!("{other:?}"),
                });
            }
            Message::CloseForward {
                reason: Some(_), ..
            } => *lock(&seen) = true,
            _ => {}
        };
        let (_, read) = with_server(handler, |port| {
            let mut local = connect(port);
            let mut byte = [0u8; 1];
            let read = local.read(&mut byte).unwrap_or(0);
            // The client's close reaches the server after the local one.
            thread::sleep(Duration::from_millis(200));
            read
        });
        (*lock(&told), read)
    }

    fn shared_hearing(into: Arc<Mutex<Vec<Refused>>>) -> Shared<Vec<u8>> {
        Shared {
            block: BlockId::from_uuid(Uuid::nil()),
            wr: Mutex::new(Vec::new()),
            forwards: Mutex::new(HashMap::new()),
            asked: Mutex::new(HashMap::new()),
            next: AtomicU64::new(1),
            live: AtomicUsize::new(0),
            ended: Mutex::new(None),
            refused: Box::new(move |r| lock(&into).push(r)),
        }
    }

    #[test]
    fn a_close_with_a_reason_is_reported_with_its_remote_port_once() {
        let heard = Arc::new(Mutex::new(Vec::new()));
        let shared = shared_hearing(heard.clone());
        lock(&shared.forwards).insert(7, Arc::new(Fwd::new(5173, channel().0)));
        let close = || Message::CloseForward {
            id: 7,
            reason: Some("connection refused".into()),
        };
        dispatch(&shared, close());
        dispatch(&shared, close());
        assert_eq!(
            *lock(&heard),
            [Refused {
                remote: 5173,
                reason: "connection refused".into()
            }],
            "a forward already gone is not reported again"
        );
    }

    #[test]
    fn a_close_without_a_reason_is_not_reported() {
        let heard = Arc::new(Mutex::new(Vec::new()));
        let shared = shared_hearing(heard.clone());
        lock(&shared.forwards).insert(7, Arc::new(Fwd::new(80, channel().0)));
        dispatch(
            &shared,
            Message::CloseForward {
                id: 7,
                reason: None,
            },
        );
        assert!(lock(&heard).is_empty());
        assert!(shared.find(7).is_none(), "still retired");
    }

    #[test]
    fn an_oversized_chunk_closes_that_forward_with_a_reason() {
        let bad = Message::ForwardData {
            id: 0,
            data: vec![0; FORWARD_CHUNK + 1],
        };
        assert_eq!(misbehaves(bad), (true, 0));
    }

    #[test]
    fn an_acknowledgment_nothing_was_sent_for_closes_that_forward() {
        assert_eq!(misbehaves(Message::ForwardAck { id: 0, n: 1 }), (true, 0));
    }

    #[test]
    fn local_connections_past_the_cap_are_closed_at_once() {
        let opened = Arc::new(Mutex::new(0usize));
        let seen = opened.clone();
        // Never answers, so every forward stays waiting for its place.
        let silent = move |_: &mut Fake, message| {
            if matches!(message, Message::OpenForward { .. }) {
                *lock(&seen) += 1;
            }
        };
        let probe = opened.clone();
        let (_, (read, count)) = with_server(silent, move |port| {
            let held: Vec<_> = (0..MAX_FORWARDS).map(|_| connect(port)).collect();
            let mut extra = connect(port);
            let mut byte = [0u8; 1];
            let read = extra.read(&mut byte).unwrap_or(0);
            // The server sees the opens a moment after the client sends them.
            thread::sleep(Duration::from_millis(300));
            let count = *lock(&probe);
            drop(held);
            (read, count)
        });
        assert_eq!(read, 0, "the extra connection is closed");
        assert_eq!(count, MAX_FORWARDS, "and never asked for");
    }

    #[test]
    fn a_write_to_a_slow_reader_gives_up_when_cancelled() {
        struct Stuck;
        impl Write for Stuck {
            fn write(&mut self, _: &[u8]) -> io::Result<usize> {
                Err(io::ErrorKind::WouldBlock.into())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let tries = std::cell::Cell::new(0);
        let cancelled = || {
            tries.set(tries.get() + 1);
            tries.get() > 3
        };
        assert!(!write_until(&mut Stuck, b"x", &cancelled));
        assert_eq!(tries.get(), 4, "it retried until told to stop");
        assert!(write_until(&mut Vec::new(), b"x", &|| false));
    }
}

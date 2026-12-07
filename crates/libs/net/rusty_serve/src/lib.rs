//! A small blocking HTTP/1.1 server for a JSON API plus a built web UI,
//! on `rusty_http`'s framing: `std::net` sockets, one thread per
//! connection, no async runtime. Extracted from `rusty_tick`'s `server.rs`
//! when `rusty_fair_play` needed the same file (its ADR-0001), so the two
//! apps share one copy.
//!
//! The server owns the socket and nothing else: a [`Handler`] answers one
//! parsed [`Request`] with one [`Response`] and never sees a byte of the
//! transport, so every route is testable without a network. Chosen over
//! an async runtime deliberately: a personal server has a handful of
//! concurrent connections and one store behind one lock, so there is no
//! I/O concurrency for a runtime to exploit. Bounds on head size, body
//! size, idle time and connection count keep a slow or hostile client
//! from holding resources.
//!
//! TLS is not here: [`Server::with_accept_wrapper`] lets the caller wrap each
//! accepted [`TcpStream`](std::net::TcpStream) (in a TLS stream, say) before
//! any HTTP is parsed, so this crate stays free of a TLS dependency.
//!
//! Paths outside `/api`, `/health` and any [`Server::with_handler_paths`]
//! serve the built web UI from a directory when one is set
//! ([`Server::with_web_dir`]), with a strict
//! `Content-Security-Policy`; see [`static_files`] for the path rules.

pub mod static_files;

use rusty_http::body::{request_framing, Framing};
use rusty_http::head::ResponseHead;
use rusty_http::sync::SyncTransport;
use rusty_http::{Method, StatusCode, TransportError, TransportResult, Version};

/// Re-exported so a handler can name the header type without depending on
/// `rusty_http` itself.
pub use rusty_http::HeaderMap;
use std::io::{self, Read, Write};
use std::marker::PhantomData;
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const MAX_HEAD_BYTES: usize = 16 * 1024;
/// Largest request body accepted.
pub const MAX_BODY_BYTES: u64 = 1024 * 1024;
const IDLE_TIMEOUT: Duration = Duration::from_secs(30);
pub const DEFAULT_MAX_CONNECTIONS: usize = 64;

/// The bounds a [`Server`] enforces. [`Limits::default`] is what a server
/// has without [`Server::with_limits`]: [`DEFAULT_MAX_CONNECTIONS`],
/// [`MAX_BODY_BYTES`] and a 30 second idle time. Raise them deliberately: a
/// connection is a thread, and a body is held in memory whole.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Connections served at once; one more is answered `503` and closed.
    /// A long-lived stream holds its connection for its whole life.
    pub max_connections: usize,
    /// Largest request body accepted; a larger `Content-Length` gets `413`.
    pub max_body_bytes: u64,
    /// How long a connection may sit without a complete request, and how
    /// long a single write to a slow reader may block.
    pub idle_timeout: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_connections: DEFAULT_MAX_CONNECTIONS,
            max_body_bytes: MAX_BODY_BYTES,
            idle_timeout: IDLE_TIMEOUT,
        }
    }
}

/// A parsed request, as a [`Handler`] sees it.
pub struct Request<'a> {
    pub method: &'a Method,
    /// Origin-form target: path and optional `?query`.
    pub target: &'a str,
    pub authorization: Option<&'a str>,
    pub if_match: Option<&'a str>,
    /// Every header, for a handler that needs more than the two above (a
    /// webhook's signature, say).
    pub headers: &'a HeaderMap,
    pub body: &'a [u8],
}

/// What a [`Handler`] answers: a status, a body and any extra headers.
pub struct Response {
    pub status: StatusCode,
    pub body: Body,
    /// Headers added to the defaults, set with [`Response::with_header`]. A
    /// header here replaces a default of the same name.
    pub headers: HeaderMap,
}

/// Why [`Response::with_header`] refused a header.
#[derive(Debug)]
pub enum HeaderError {
    /// The name or value is not a valid header (a control character, say).
    Invalid(rusty_http::Error),
    /// The server owns this header: it frames the message (`Content-Length`,
    /// `Transfer-Encoding`) or manages the connection (`Connection`).
    Reserved(String),
}

impl std::fmt::Display for HeaderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            HeaderError::Invalid(e) => write!(f, "invalid header: {e}"),
            HeaderError::Reserved(name) => write!(f, "header {name:?} is set by the server"),
        }
    }
}

impl std::error::Error for HeaderError {}

/// Headers a handler may not set, because the server frames the message
/// and manages the connection itself.
const RESERVED_HEADERS: [&str; 3] = ["content-length", "transfer-encoding", "connection"];

/// A response body: a JSON document written whole, or a stream of chunks
/// written as they are produced.
pub enum Body {
    /// A JSON document, empty for 204. Sent with `Content-Length`.
    Json(Vec<u8>),
    /// Chunks pulled from the iterator after the handler has returned and
    /// its lock is released, each written to the socket as one
    /// `Transfer-Encoding: chunked` chunk, until the iterator ends. For
    /// `text/event-stream` and other long-lived responses.
    Stream {
        /// The `Content-Type` to send.
        content_type: &'static str,
        /// The chunks. Blocking in `next` is fine: the connection thread
        /// is the only one waiting. When a write fails because the client
        /// went away, the iterator is dropped, so a producer can notice by
        /// its channel closing; the failure shows only on the next write,
        /// so a long-lived stream should yield a keep-alive chunk (an SSE
        /// comment, `: ping`) now and then.
        chunks: Box<dyn Iterator<Item = Vec<u8>> + Send>,
    },
    /// Work that produces the real response, run after the handler has
    /// returned and its lock is released, on the connection's own thread. For
    /// a route that waits on something slow (another server, say) and so must
    /// not hold up every other request. The [`Response::status`] it is built
    /// with is a placeholder; the job's own status is what is sent.
    Deferred(Job),
}

/// The work of a [`Body::Deferred`]: the status and JSON body to send.
pub type Job = Box<dyn FnOnce() -> (StatusCode, Vec<u8>) + Send>;

impl Response {
    /// A JSON response (an empty body for 204).
    pub fn json(status: StatusCode, body: Vec<u8>) -> Self {
        Self {
            status,
            body: Body::Json(body),
            headers: HeaderMap::new(),
        }
    }

    /// A streamed response; see [`Body::Stream`].
    pub fn stream(
        content_type: &'static str,
        chunks: impl Iterator<Item = Vec<u8>> + Send + 'static,
    ) -> Self {
        Self {
            status: StatusCode::OK,
            body: Body::Stream {
                content_type,
                chunks: Box::new(chunks),
            },
            headers: HeaderMap::new(),
        }
    }

    /// A response computed by `job` after the handler's lock is released; see
    /// [`Body::Deferred`]. The job gets no access to the handler, so copy
    /// whatever it needs out of the request first.
    pub fn deferred(job: impl FnOnce() -> (StatusCode, Vec<u8>) + Send + 'static) -> Self {
        Self {
            status: StatusCode::OK,
            body: Body::Deferred(Box::new(job)),
            headers: HeaderMap::new(),
        }
    }

    /// Add a response header, replacing any earlier one of the same name and
    /// any default (`Content-Type`, `WWW-Authenticate: Bearer` on a 401, ...).
    /// Works on every body kind.
    ///
    /// # Errors
    /// [`HeaderError::Invalid`] for a malformed name or value (so a handler
    /// can never inject a line break), [`HeaderError::Reserved`] for
    /// `Content-Length`, `Transfer-Encoding` and `Connection`.
    pub fn with_header(mut self, name: &str, value: &str) -> Result<Self, HeaderError> {
        if RESERVED_HEADERS
            .iter()
            .any(|r| name.eq_ignore_ascii_case(r))
        {
            return Err(HeaderError::Reserved(name.to_string()));
        }
        self.headers
            .insert(name, value)
            .map_err(HeaderError::Invalid)?;
        Ok(self)
    }

    /// A generic 500 in the error shape every handler here uses,
    /// `{"error":{"code":"internal","message":"internal error"}}` — what
    /// the transport answers when the handler is unusable (its lock is
    /// poisoned, so a handler panicked mid-write).
    pub fn internal_error() -> Self {
        Self::json(
            StatusCode::INTERNAL_SERVER_ERROR,
            br#"{"error":{"code":"internal","message":"internal error"}}"#.to_vec(),
        )
    }
}

/// The application behind the socket: one request in, one response out.
/// Called under one lock, so a handler may hold `&mut self` state.
pub trait Handler: Send {
    fn handle(&mut self, request: &Request<'_>) -> Response;
}

/// A handler that keeps no state behind `&mut self` and so needs no lock:
/// connections call it concurrently. For an application that guards its own
/// state (a database handle, a set of `Mutex`es) and whose requests are slow
/// enough that serialising them behind [`Handler`]'s one lock would hurt.
/// Any `Fn(&Request) -> Response` that is `Send + Sync` is one.
pub trait SharedHandler: Send + Sync {
    fn handle(&self, request: &Request<'_>) -> Response;
}

impl<F> SharedHandler for F
where
    F: Fn(&Request<'_>) -> Response + Send + Sync,
{
    fn handle(&self, request: &Request<'_>) -> Response {
        self(request)
    }
}

/// How the server reaches the application: under one lock, or not.
trait Dispatch: Send + Sync {
    fn call(&self, request: &Request<'_>) -> Response;
}

/// A [`Handler`] behind its one lock.
struct Locked<H>(Mutex<H>);

impl<H: Handler> Dispatch for Locked<H> {
    fn call(&self, request: &Request<'_>) -> Response {
        match self.0.lock() {
            Ok(mut handler) => handler.handle(request),
            // A poisoned lock means a handler panicked mid-write; refuse
            // rather than serve state that may be inconsistent.
            Err(_) => Response::internal_error(),
        }
    }
}

/// A [`SharedHandler`], called without a lock.
struct Unlocked<S>(S);

impl<S: SharedHandler> Dispatch for Unlocked<S> {
    fn call(&self, request: &Request<'_>) -> Response {
        self.0.handle(request)
    }
}

/// A connection the server can speak HTTP over: anything readable, writable
/// and sendable to the connection's thread. A plain [`TcpStream`] is one; so
/// is a TLS stream a [`Server::with_accept_wrapper`] closure builds around it.
pub trait Conn: Read + Write + Send {}

impl<T: Read + Write + Send> Conn for T {}

/// Wraps each accepted [`TcpStream`] before any HTTP is parsed; see
/// [`Server::with_accept_wrapper`].
pub type AcceptWrapper = Arc<dyn Fn(TcpStream) -> io::Result<Box<dyn Conn>> + Send + Sync>;

struct App {
    handler: Box<dyn Dispatch>,
    /// Built web UI to serve at `/`, if any.
    web_dir: Option<PathBuf>,
    /// Paths a `GET` of reaches the handler even with a web UI set.
    handler_paths: Vec<String>,
}

/// A bound server. `H` is the handler type for a server made with
/// [`Server::bind`] and `()` for one made with [`Server::bind_shared`].
pub struct Server<H = ()> {
    listener: TcpListener,
    app: Arc<App>,
    stop: Arc<AtomicBool>,
    /// Requests being served now, from the head read to the last byte written.
    busy: Arc<AtomicUsize>,
    limits: Limits,
    wrapper: Option<AcceptWrapper>,
    handshake_timeout: Option<Duration>,
    handler: PhantomData<fn() -> H>,
}

/// Stops a running [`Server`]; cloneable and usable from another thread.
#[derive(Clone)]
pub struct ShutdownHandle {
    stop: Arc<AtomicBool>,
    busy: Arc<AtomicUsize>,
    addr: SocketAddr,
}

impl ShutdownHandle {
    pub fn shutdown(&self) {
        self.stop.store(true, Ordering::SeqCst);
        // Wake the blocking `accept` so the loop sees the flag.
        let _ = TcpStream::connect(self.addr);
    }

    /// Wait up to `within` for every request being served to be fully answered: handler
    /// returned, deferred job run, last byte of the body or stream written. `true` if none is
    /// left. Connections idle between requests do not count. Call it after [`Server::run`]
    /// has returned (it stops accepting; the connection threads outlive it).
    ///
    /// Once [`ShutdownHandle::shutdown`] has been called no further request is served: one
    /// that arrives on a connection that was already open is dropped unanswered and the
    /// connection closed, and an answer still being written says `Connection: close`. So the
    /// count only falls from then on, and a `true` stays true.
    pub fn wait_idle(&self, within: Duration) -> bool {
        let end = Instant::now() + within;
        while self.busy.load(Ordering::SeqCst) > 0 {
            if Instant::now() >= end {
                return false;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        true
    }
}

/// Counts one request in [`Server::busy`] for as long as it is held.
struct Busy<'a>(&'a AtomicUsize);

impl<'a> Busy<'a> {
    fn enter(count: &'a AtomicUsize) -> Self {
        count.fetch_add(1, Ordering::SeqCst);
        Self(count)
    }
}

impl Drop for Busy<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

impl<H: Handler + 'static> Server<H> {
    pub fn bind(addr: SocketAddr, handler: H) -> io::Result<Self> {
        Self::with_dispatch(addr, Box::new(Locked(Mutex::new(handler))))
    }
}

impl Server {
    /// Bind a server whose handler is called by every connection at once,
    /// with no lock; see [`SharedHandler`].
    pub fn bind_shared(
        addr: SocketAddr,
        handler: impl SharedHandler + 'static,
    ) -> io::Result<Self> {
        Self::with_dispatch(addr, Box::new(Unlocked(handler)))
    }
}

impl<H> Server<H> {
    fn with_dispatch(addr: SocketAddr, handler: Box<dyn Dispatch>) -> io::Result<Self> {
        Ok(Self {
            listener: TcpListener::bind(addr)?,
            app: Arc::new(App {
                handler,
                web_dir: None,
                handler_paths: Vec::new(),
            }),
            stop: Arc::new(AtomicBool::new(false)),
            busy: Arc::new(AtomicUsize::new(0)),
            limits: Limits::default(),
            wrapper: None,
            handshake_timeout: None,
            handler: PhantomData,
        })
    }

    /// Serve the built web UI in `dir` for every `GET` outside `/api`,
    /// `/health` and the [`Server::with_handler_paths`].
    #[must_use]
    pub fn with_web_dir(mut self, dir: PathBuf) -> Self {
        // No other handle exists before `run`, so this never clones.
        if let Some(app) = Arc::get_mut(&mut self.app) {
            app.web_dir = Some(dir);
        }
        self
    }

    /// Send a `GET` of any of `paths` (exact, without the query) to the
    /// handler rather than the web UI: an endpoint outside `/api`, such as
    /// OAuth's `/authorize` or `/.well-known/...` metadata.
    #[must_use]
    pub fn with_handler_paths(mut self, paths: &[&str]) -> Self {
        // No other handle exists before `run`, so this never clones.
        if let Some(app) = Arc::get_mut(&mut self.app) {
            app.handler_paths
                .extend(paths.iter().map(|path| (*path).to_owned()));
        }
        self
    }

    /// Replace the default [`Limits`].
    #[must_use]
    pub fn with_limits(mut self, limits: Limits) -> Self {
        self.limits = limits;
        self
    }

    /// Wrap every accepted connection with `wrapper` before HTTP is parsed:
    /// the seam for TLS (`rusty_serve` itself knows no TLS). Without it the
    /// connection is the bare [`TcpStream`], as before.
    ///
    /// The wrapper runs on the connection's own thread, not the accept loop,
    /// after the idle timeout is set as the socket's read and write timeout,
    /// so a client that stalls mid-handshake is cut off at the idle limit
    /// and holds no other connection up. A handshake should be completed
    /// inside the wrapper so that its failure is an `Err` here. On `Err`
    /// (or a panic) the connection is dropped, closing the socket, and its
    /// slot in [`Limits::max_connections`] is freed; no response is sent.
    /// A connection refused for being over that limit is never wrapped: it
    /// is closed with a plain `503` on the raw socket, which a TLS client
    /// sees as a failed handshake.
    #[must_use]
    pub fn with_accept_wrapper(
        mut self,
        wrapper: impl Fn(TcpStream) -> io::Result<Box<dyn Conn>> + Send + Sync + 'static,
    ) -> Self {
        self.wrapper = Some(Arc::new(wrapper));
        self
    }

    /// Bound the whole accept wrapper (a TLS handshake, say) to `timeout`
    /// in total. [`Limits::idle_timeout`] bounds each single read, so a
    /// client dripping a byte at a time could otherwise hold a connection
    /// slot indefinitely. A watchdog shuts the socket down at the deadline,
    /// which fails the wrapper's blocked read or write; the connection is
    /// then closed and its slot freed. Applies only with
    /// [`Server::with_accept_wrapper`]; unset by default (no total bound).
    /// A wrapper that returns `Ok` after the deadline has fired is treated
    /// as timed out and the connection is closed, so the outcome does not
    /// depend on which side won the race. Once the wrapper has returned in
    /// time, the deadline no longer applies. A `timeout` under 1 ms is
    /// raised to 1 ms, so a zero timeout cannot be set.
    #[must_use]
    pub fn with_handshake_timeout(mut self, timeout: Duration) -> Self {
        self.handshake_timeout = Some(timeout.max(Duration::from_millis(1)));
        self
    }

    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.listener.local_addr()
    }

    pub fn shutdown_handle(&self) -> io::Result<ShutdownHandle> {
        Ok(ShutdownHandle {
            stop: Arc::clone(&self.stop),
            busy: Arc::clone(&self.busy),
            addr: self.local_addr()?,
        })
    }

    /// Accept connections until [`ShutdownHandle::shutdown`].
    pub fn run(self) -> io::Result<()> {
        let active = Arc::new(AtomicUsize::new(0));
        for stream in self.listener.incoming() {
            if self.stop.load(Ordering::SeqCst) {
                break;
            }
            let Ok(stream) = stream else { continue };
            if active.load(Ordering::SeqCst) >= self.limits.max_connections {
                refuse(stream);
                continue;
            }
            active.fetch_add(1, Ordering::SeqCst);
            let (app, active, limits) = (Arc::clone(&self.app), Arc::clone(&active), self.limits);
            let (busy, stop) = (Arc::clone(&self.busy), Arc::clone(&self.stop));
            let wrapper = self.wrapper.clone();
            let handshake_timeout = self.handshake_timeout;
            std::thread::spawn(move || {
                // Frees the slot however the thread ends, a panic included.
                let slot = Arc::new(Slot::new(active));
                let _ = serve_stream(
                    stream,
                    wrapper.as_ref().map(|w| (w, handshake_timeout)),
                    &slot,
                    &app,
                    limits,
                    &busy,
                    &stop,
                );
            });
        }
        Ok(())
    }
}

/// One of [`Limits::max_connections`], given back once: when the handshake
/// deadline cuts the connection, or else when the last holder drops it.
struct Slot {
    active: Arc<AtomicUsize>,
    held: AtomicBool,
}

impl Slot {
    fn new(active: Arc<AtomicUsize>) -> Self {
        Self {
            active,
            held: AtomicBool::new(true),
        }
    }

    fn release(&self) {
        if self.held.swap(false, Ordering::SeqCst) {
            self.active.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.release();
    }
}

/// Set the idle limits on the socket, then serve it: bare, or wrapped first.
/// The timeouts come first so they also bound a wrapper's handshake.
fn serve_stream(
    stream: TcpStream,
    wrapper: Option<(&AcceptWrapper, Option<Duration>)>,
    slot: &Arc<Slot>,
    app: &App,
    limits: Limits,
    busy: &AtomicUsize,
    stop: &AtomicBool,
) -> TransportResult<()> {
    stream.set_read_timeout(Some(limits.idle_timeout))?;
    stream.set_write_timeout(Some(limits.idle_timeout))?;
    match wrapper {
        None => serve_connection(stream, app, limits, busy, stop),
        Some((wrap, deadline)) => {
            let conn = wrap_within(wrap, stream, deadline, slot)?;
            serve_connection(conn, app, limits, busy, stop)
        }
    }
}

/// Run `wrap`, shutting the socket down and giving back its `slot` if it
/// takes longer than `deadline` in total. The watchdog is told to stand down
/// when `wrap` returns or panics. If it had already fired, the result is a
/// timeout error even when `wrap` returned `Ok`, because the socket is
/// already shut down.
fn wrap_within(
    wrap: &AcceptWrapper,
    stream: TcpStream,
    deadline: Option<Duration>,
    slot: &Arc<Slot>,
) -> io::Result<Box<dyn Conn>> {
    let Some(deadline) = deadline else {
        return wrap(stream);
    };
    let watched = stream.try_clone()?;
    let cut = Arc::clone(slot);
    let (done, wait) = std::sync::mpsc::channel::<()>();
    let watchdog = std::thread::Builder::new()
        .name("rusty_serve-handshake-watchdog".into())
        .spawn(move || {
            // Nothing is ever sent: a dropped `done` is a disconnect (stand
            // down), and only a timeout fires.
            if wait.recv_timeout(deadline) == Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
                let _ = watched.shutdown(std::net::Shutdown::Both);
                // The shutdown does not wake a read already blocked on every
                // platform (Windows), so the wrapper may sit until its idle
                // timeout; the connection is over, so its slot is not.
                cut.release();
                true
            } else {
                false
            }
        })?;
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| wrap(stream)));
    drop(done);
    let fired = watchdog.join().unwrap_or(false);
    match result {
        Ok(Ok(_)) if fired => Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "handshake deadline passed",
        )),
        Ok(r) => r,
        Err(panic) => std::panic::resume_unwind(panic),
    }
}

/// Best-effort 503 to a connection over the limit.
fn refuse(stream: TcpStream) {
    let mut transport = SyncTransport::new(stream);
    let _ = write_response(
        &mut transport,
        StatusCode::SERVICE_UNAVAILABLE,
        b"",
        false,
        &HeaderMap::new(),
    );
}

fn serve_connection<T: Read + Write>(
    stream: T,
    app: &App,
    limits: Limits,
    busy: &AtomicUsize,
    stop: &AtomicBool,
) -> TransportResult<()> {
    let mut transport = SyncTransport::new(stream);
    loop {
        let head = match transport.read_request_head(MAX_HEAD_BYTES) {
            Ok(head) => head,
            // A malformed head gets an answer; a closed or timed-out
            // connection just ends.
            Err(TransportError::Http(_)) => {
                return write_response(
                    &mut transport,
                    StatusCode::BAD_REQUEST,
                    b"",
                    false,
                    &HeaderMap::new(),
                );
            }
            Err(e) => return Err(e),
        };
        // Busy until this iteration ends, which is after the response is written. Counted
        // *before* the stop flag is read: a request that finds the flag clear was therefore
        // counted before the stop began, so the wait for idle (which starts after it) sees it;
        // one that finds it set is dropped unserved, and the client sees the connection close.
        let _busy = Busy::enter(busy);
        if stop.load(Ordering::SeqCst) {
            return Ok(());
        }
        let body = match request_framing(&head.headers) {
            Ok(Framing::None) => Vec::new(),
            Ok(Framing::ContentLength(len)) if len <= limits.max_body_bytes => {
                transport.read_content_length_body(len, limits.max_body_bytes)?
            }
            Ok(Framing::ContentLength(_)) => {
                return write_response(
                    &mut transport,
                    StatusCode::PAYLOAD_TOO_LARGE,
                    b"",
                    false,
                    &HeaderMap::new(),
                );
            }
            // Chunked request bodies are not supported; clients send a length.
            Ok(_) => {
                return write_response(
                    &mut transport,
                    StatusCode::LENGTH_REQUIRED,
                    b"",
                    false,
                    &HeaderMap::new(),
                );
            }
            Err(_) => {
                return write_response(
                    &mut transport,
                    StatusCode::BAD_REQUEST,
                    b"",
                    false,
                    &HeaderMap::new(),
                );
            }
        };
        let keep_alive = wants_keep_alive(&head.headers, head.version);
        if let Some(asset) = static_asset(app, &head.method, &head.target) {
            write_asset(&mut transport, &asset, keep_alive)?;
            if !keep_alive {
                return Ok(());
            }
            continue;
        }
        let request = Request {
            method: &head.method,
            target: &head.target,
            authorization: head.headers.get("authorization"),
            if_match: head.headers.get("if-match"),
            headers: &head.headers,
            body: &body,
        };
        let response = app.handler.call(&request);
        let extra = &response.headers;
        // Whether the connection stays open is decided as the answer is written, not when the
        // request came in: a stop may have begun since (a deferred job can take a long time).
        let keep_alive = match response.body {
            Body::Json(body) => {
                let keep_alive = stay_open(keep_alive, stop);
                write_response(&mut transport, response.status, &body, keep_alive, extra)?;
                keep_alive
            }
            Body::Deferred(job) => {
                let (status, body) = job();
                let keep_alive = stay_open(keep_alive, stop);
                write_response(&mut transport, status, &body, keep_alive, extra)?;
                keep_alive
            }
            Body::Stream {
                content_type,
                chunks,
            } => {
                let keep_alive = stay_open(keep_alive, stop);
                write_stream(
                    &mut transport,
                    response.status,
                    content_type,
                    chunks,
                    keep_alive,
                    extra,
                )?;
                keep_alive
            }
        };
        if !keep_alive {
            return Ok(());
        }
    }
}

/// A connection stays open for another request unless the client asked otherwise or a stop has
/// begun: a connection does not outlive a stop by taking more requests.
fn stay_open(wanted: bool, stop: &AtomicBool) -> bool {
    wanted && !stop.load(Ordering::SeqCst)
}

/// Send a streamed body as chunked transfer encoding, one chunk per
/// iterator item, ending the body when the iterator does. Nothing is
/// buffered: each chunk reaches the socket before the next is pulled, so
/// a client sees events as the handler's producer emits them.
fn write_stream<T: Read + Write>(
    transport: &mut SyncTransport<T>,
    status: StatusCode,
    content_type: &'static str,
    chunks: Box<dyn Iterator<Item = Vec<u8>> + Send>,
    keep_alive: bool,
    extra: &HeaderMap,
) -> TransportResult<()> {
    let mut headers = HeaderMap::new();
    let _ = headers.insert("Content-Type", content_type);
    let _ = headers.insert("Transfer-Encoding", "chunked");
    let _ = headers.insert("Cache-Control", "no-store");
    let _ = headers.insert("X-Content-Type-Options", "nosniff");
    if !keep_alive {
        let _ = headers.insert("Connection", "close");
    }
    overlay(&mut headers, extra);
    transport.write_response_head(&ResponseHead {
        status,
        reason: status.canonical_reason().unwrap_or("").to_string(),
        version: Version::Http11,
        headers,
    })?;
    for chunk in chunks {
        transport.write_chunk(&chunk)?;
    }
    transport.write_chunked_end()
}

/// The web UI file for a `GET` outside the API, when a UI directory is set.
fn static_asset(app: &App, method: &Method, target: &str) -> Option<static_files::Asset> {
    let root = app.web_dir.as_ref()?;
    if method != &Method::Get {
        return None;
    }
    let path = target.split('?').next().unwrap_or("");
    if path == "/health" || path == "/api" || path.starts_with("/api/") {
        return None;
    }
    if app.handler_paths.iter().any(|p| p == path) {
        return None;
    }
    static_files::load(root, path)
}

fn wants_keep_alive(headers: &HeaderMap, version: Version) -> bool {
    let connection = headers.get("connection").unwrap_or("");
    if connection.eq_ignore_ascii_case("close") {
        return false;
    }
    version == Version::Http11 || connection.eq_ignore_ascii_case("keep-alive")
}

/// Apply a handler's extra headers over the defaults. They were validated
/// by [`Response::with_header`], so the inserts cannot fail.
fn overlay(headers: &mut HeaderMap, extra: &HeaderMap) {
    for (name, value) in extra.iter() {
        let _ = headers.insert(name, value);
    }
}

fn write_response<T: Read + Write>(
    transport: &mut SyncTransport<T>,
    status: StatusCode,
    body: &[u8],
    keep_alive: bool,
    extra: &HeaderMap,
) -> TransportResult<()> {
    let mut headers = HeaderMap::new();
    if status != StatusCode::NO_CONTENT {
        let _ = headers.insert("Content-Length", &body.len().to_string());
    }
    if !body.is_empty() {
        let _ = headers.insert("Content-Type", "application/json");
    }
    if status == StatusCode::UNAUTHORIZED {
        let _ = headers.insert("WWW-Authenticate", "Bearer");
    }
    let _ = headers.insert("Cache-Control", "no-store");
    let _ = headers.insert("X-Content-Type-Options", "nosniff");
    if !keep_alive {
        let _ = headers.insert("Connection", "close");
    }
    overlay(&mut headers, extra);
    transport.write_response_head(&ResponseHead {
        status,
        reason: status.canonical_reason().unwrap_or("").to_string(),
        version: Version::Http11,
        headers,
    })?;
    if !body.is_empty() {
        transport.write_body(body)?;
    }
    Ok(())
}

/// Send a static asset. Pages get a strict CSP; nothing is cached so a
/// rebuilt UI shows up on reload.
fn write_asset<T: Read + Write>(
    transport: &mut SyncTransport<T>,
    asset: &static_files::Asset,
    keep_alive: bool,
) -> TransportResult<()> {
    let mut headers = HeaderMap::new();
    let _ = headers.insert("Content-Length", &asset.body.len().to_string());
    let _ = headers.insert("Content-Type", asset.content_type);
    let _ = headers.insert("Cache-Control", "no-cache");
    let _ = headers.insert("X-Content-Type-Options", "nosniff");
    if asset.content_type.starts_with("text/html") {
        let _ = headers.insert("Content-Security-Policy", CSP);
        let _ = headers.insert("X-Frame-Options", "DENY");
        let _ = headers.insert("Referrer-Policy", "no-referrer");
    }
    if !keep_alive {
        let _ = headers.insert("Connection", "close");
    }
    transport.write_response_head(&ResponseHead {
        status: StatusCode::OK,
        reason: "OK".to_string(),
        version: Version::Http11,
        headers,
    })?;
    transport.write_body(&asset.body)
}

/// Scripts and styles only from this origin; the UI talks only to this
/// origin's API. Inline styles are allowed because a UI sets colours from
/// data (a list's, a suit's) through the `style` attribute.
const CSP: &str = "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; \
img-src 'self' data:; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'";

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    /// Held shut until a test opens it; see `/api/slow`.
    static GATE: std::sync::LazyLock<(Mutex<bool>, std::sync::Condvar)> =
        std::sync::LazyLock::new(|| (Mutex::new(false), std::sync::Condvar::new()));

    /// Echoes the method and target as JSON; `/boom` panics so the lock
    /// poisons.
    struct Echo;

    impl Handler for Echo {
        fn handle(&mut self, request: &Request<'_>) -> Response {
            assert!(request.target != "/api/boom", "poison the lock");
            if request.target == "/api/slow" {
                // Answered only once the test opens the gate, and not under the lock.
                return Response::deferred(|| {
                    let (open, opened) = &*GATE;
                    let _guard = opened
                        .wait_while(open.lock().unwrap(), |open| !*open)
                        .unwrap();
                    (StatusCode::ACCEPTED, br#"{"slow":true}"#.to_vec())
                });
            }
            if request.target == "/api/stream" {
                // Three chunks, the second produced after the first was sent.
                return Response::stream(
                    "text/event-stream",
                    (1..=3).map(|n| format!("data: {n}\n\n").into_bytes()),
                );
            }
            Response::json(
                StatusCode::OK,
                format!(
                    r#"{{"method":"{:?}","target":"{}","ifMatch":{}}}"#,
                    request.method,
                    request.target,
                    request
                        .if_match
                        .map_or("null".to_string(), |v| format!("\"{v}\""))
                )
                .into_bytes(),
            )
        }
    }

    fn start(web_dir: Option<PathBuf>) -> (SocketAddr, ShutdownHandle) {
        let mut server = Server::bind("127.0.0.1:0".parse().unwrap(), Echo)
            .unwrap()
            .with_handler_paths(&["/.well-known/oauth-authorization-server"]);
        if let Some(dir) = web_dir {
            server = server.with_web_dir(dir);
        }
        let addr = server.local_addr().unwrap();
        let stop = server.shutdown_handle().unwrap();
        std::thread::spawn(move || server.run().unwrap());
        (addr, stop)
    }

    fn exchange(addr: SocketAddr, raw: &str) -> String {
        let mut stream = TcpStream::connect(addr).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        stream.write_all(raw.as_bytes()).unwrap();
        let mut out = String::new();
        let _ = stream.read_to_string(&mut out);
        out
    }

    fn status(response: &str) -> u16 {
        response.split(' ').nth(1).unwrap().parse().unwrap()
    }

    #[test]
    fn routes_api_to_the_handler_and_the_rest_to_the_ui() {
        let web = tempfile::tempdir().unwrap();
        std::fs::write(web.path().join("index.html"), "<html>ui</html>").unwrap();
        let (addr, stop) = start(Some(web.path().to_path_buf()));

        let api = exchange(
            addr,
            "GET /api/v1/x?y=1 HTTP/1.1\r\nHost: t\r\nConnection: close\r\nIf-Match: \"7\"\r\n\r\n",
        );
        assert_eq!(status(&api), 200);
        assert!(api.contains(r#""target":"/api/v1/x?y=1""#));
        assert!(
            api.contains(r#""ifMatch":""7"""#),
            "the header is passed through verbatim, quotes included"
        );
        assert!(api.contains("Content-Type: application/json"));

        for path in ["/", "/deck/abc", "/assets/missing.js"] {
            let page = exchange(
                addr,
                &format!("GET {path} HTTP/1.1\r\nHost: t\r\nConnection: close\r\n\r\n"),
            );
            assert_eq!(status(&page), 200, "{path}");
            assert!(page.contains("Content-Security-Policy"), "{path}");
            assert!(page.ends_with("<html>ui</html>"), "{path}");
        }
        // A handler path is the handler's, even for a GET; its query is ignored.
        let claimed = exchange(
            addr,
            "GET /.well-known/oauth-authorization-server?x=1 HTTP/1.1\r\nHost: t\r\nConnection: close\r\n\r\n",
        );
        assert!(claimed.contains(r#""method":"Get""#), "{claimed}");
        // A non-GET outside the API still reaches the handler.
        let post = exchange(
            addr,
            "POST /anything HTTP/1.1\r\nHost: t\r\nConnection: close\r\nContent-Length: 0\r\n\r\n",
        );
        assert!(post.contains(r#""method":"Post""#));
        stop.shutdown();
    }

    #[test]
    fn limits_and_malformed_input_are_answered_not_served() {
        let (addr, stop) = start(None);
        let too_big = exchange(
            addr,
            &format!(
                "POST /api HTTP/1.1\r\nHost: t\r\nContent-Length: {}\r\n\r\n",
                MAX_BODY_BYTES + 1
            ),
        );
        assert_eq!(status(&too_big), 413);
        let chunked = exchange(
            addr,
            "POST /api HTTP/1.1\r\nHost: t\r\nTransfer-Encoding: chunked\r\n\r\n",
        );
        assert_eq!(status(&chunked), 411);
        let garbage = exchange(addr, "not http\r\n\r\n");
        assert_eq!(status(&garbage), 400);
        // A handler panic poisons the lock; later requests get a 500, not a hang.
        let boom = exchange(
            addr,
            "GET /api/boom HTTP/1.1\r\nHost: t\r\nConnection: close\r\n\r\n",
        );
        assert!(
            boom.is_empty() || status(&boom) >= 500,
            "the panicking connection ends"
        );
        let after = exchange(
            addr,
            "GET /api/v1/x HTTP/1.1\r\nHost: t\r\nConnection: close\r\n\r\n",
        );
        assert_eq!(status(&after), 500);
        assert!(after.contains(r#""code":"internal""#));
        stop.shutdown();
    }

    #[test]
    fn a_streamed_body_is_chunked_and_keeps_the_connection_usable() {
        let (addr, stop) = start(None);
        let mut stream = TcpStream::connect(addr).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        stream
            .write_all(b"GET /api/stream HTTP/1.1\r\nHost: t\r\n\r\n")
            .unwrap();
        stream
            .write_all(b"GET /api/after HTTP/1.1\r\nHost: t\r\nConnection: close\r\n\r\n")
            .unwrap();
        let mut out = String::new();
        let _ = stream.read_to_string(&mut out);
        let (first, second) = out.split_once("HTTP/1.1 200 OK\r\nContent-Length").unwrap();
        assert!(
            first.contains("Content-Type: text/event-stream\r\n"),
            "{first}"
        );
        assert!(first.contains("Transfer-Encoding: chunked\r\n"), "{first}");
        assert!(!first.contains("Content-Length"), "{first}");
        assert!(
            first
                .ends_with("9\r\ndata: 1\n\n\r\n9\r\ndata: 2\n\n\r\n9\r\ndata: 3\n\n\r\n0\r\n\r\n"),
            "{first:?}"
        );
        assert!(
            second.contains("/api/after"),
            "keep-alive survives a stream"
        );
        stop.shutdown();
    }

    #[test]
    fn a_deferred_response_runs_without_the_lock_so_other_requests_are_not_held_up() {
        let (addr, stop) = start(None);
        let slow = std::thread::spawn(move || {
            exchange(
                addr,
                "GET /api/slow HTTP/1.1\r\nHost: t\r\nConnection: close\r\n\r\n",
            )
        });
        // Give the slow request time to reach its job and start waiting.
        std::thread::sleep(Duration::from_millis(300));
        let fast = exchange(
            addr,
            "GET /api/fast HTTP/1.1\r\nHost: t\r\nConnection: close\r\n\r\n",
        );
        assert_eq!(status(&fast), 200, "answered while the slow one waits");
        assert!(!slow.is_finished(), "the slow one is still waiting");

        let (open, opened) = &*GATE;
        *open.lock().unwrap() = true;
        opened.notify_all();
        let slow = slow.join().unwrap();
        assert_eq!(status(&slow), 202, "the job's own status is what is sent");
        assert!(slow.ends_with(r#"{"slow":true}"#), "{slow}");
        stop.shutdown();
    }

    /// `/api/a` waits, in its deferred job, until the test opens the gate; anything else is answered at once.
    struct Gated(Arc<(Mutex<bool>, std::sync::Condvar)>);

    impl SharedHandler for Gated {
        fn handle(&self, request: &Request<'_>) -> Response {
            if request.target != "/api/a" {
                return Response::json(StatusCode::OK, br#"{"quick":true}"#.to_vec());
            }
            let gate = Arc::clone(&self.0);
            Response::deferred(move || {
                let (open, opened) = &*gate;
                let _held = opened
                    .wait_while(open.lock().unwrap(), |open| !*open)
                    .unwrap();
                (StatusCode::OK, br#"{"done":true}"#.to_vec())
            })
        }
    }

    fn open(gate: &(Mutex<bool>, std::sync::Condvar)) {
        *gate.0.lock().unwrap() = true;
        gate.1.notify_all();
    }

    #[test]
    fn wait_idle_waits_for_a_response_being_served_and_gives_up_at_its_deadline() {
        let gate = Arc::new((Mutex::new(false), std::sync::Condvar::new()));
        let server =
            Server::bind_shared("127.0.0.1:0".parse().unwrap(), Gated(Arc::clone(&gate))).unwrap();
        let addr = server.local_addr().unwrap();
        let stop = server.shutdown_handle().unwrap();
        let accepting = std::thread::spawn(move || server.run().unwrap());
        let client = std::thread::spawn(move || {
            exchange(
                addr,
                "GET /api/a HTTP/1.1\r\nHost: t\r\nConnection: close\r\n\r\n",
            )
        });
        std::thread::sleep(Duration::from_millis(150));

        stop.shutdown();
        accepting.join().unwrap();
        let started = Instant::now();
        assert!(
            !stop.wait_idle(Duration::from_millis(100)),
            "a request still in its job is not idle"
        );
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "it gave up at the deadline"
        );

        let release = Arc::clone(&gate);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150));
            open(&release);
        });
        assert!(
            stop.wait_idle(Duration::from_secs(10)),
            "idle once it is answered"
        );
        let reply = client.join().unwrap();
        assert_eq!(status(&reply), 200, "{reply}");
        assert!(
            reply.ends_with(r#"{"done":true}"#),
            "answered in full: {reply}"
        );
    }

    #[test]
    fn after_a_stop_an_open_connection_is_not_served_again_and_an_answer_in_progress_closes_it() {
        let gate = Arc::new((Mutex::new(false), std::sync::Condvar::new()));
        let server =
            Server::bind_shared("127.0.0.1:0".parse().unwrap(), Gated(Arc::clone(&gate))).unwrap();
        let addr = server.local_addr().unwrap();
        let stop = server.shutdown_handle().unwrap();
        let accepting = std::thread::spawn(move || server.run().unwrap());

        // Connection B is open and has been served once, so it is established before the stop.
        let mut b = TcpStream::connect(addr).unwrap();
        b.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        b.write_all(b"GET /api/b0 HTTP/1.1\r\nHost: t\r\n\r\n")
            .unwrap();
        let mut seen = Vec::new();
        let mut byte = [0u8; 1];
        while !seen.ends_with(br#"{"quick":true}"#) {
            assert_eq!(b.read(&mut byte).unwrap(), 1, "closed early");
            seen.push(byte[0]);
        }

        // Connection A: a request held in its job when the stop begins.
        let mut a = TcpStream::connect(addr).unwrap();
        a.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        a.write_all(b"GET /api/a HTTP/1.1\r\nHost: t\r\n\r\n")
            .unwrap();
        std::thread::sleep(Duration::from_millis(150));
        stop.shutdown();
        accepting.join().unwrap();

        // B asks for more work after the stop. It would be answered at once if it were served;
        // the connection is closed instead, with nothing written.
        b.write_all(b"GET /api/b1 HTTP/1.1\r\nHost: t\r\n\r\n")
            .unwrap();
        let mut got = String::new();
        let _ = b.read_to_string(&mut got);
        assert!(got.is_empty(), "not served after the stop: {got}");

        open(&gate);
        let mut reply = String::new();
        let _ = a.read_to_string(&mut reply);
        assert_eq!(status(&reply), 200, "{reply}");
        assert!(
            reply.to_ascii_lowercase().contains("connection: close"),
            "an answer written during a stop closes its connection: {reply}"
        );
        assert!(stop.wait_idle(Duration::from_secs(5)));
    }

    #[test]
    fn wait_idle_does_not_wait_for_a_connection_idle_between_requests() {
        let (addr, stop) = start(None);
        let mut stream = TcpStream::connect(addr).unwrap();
        stream
            .write_all(b"GET /api/fast HTTP/1.1\r\nHost: t\r\n\r\n")
            .unwrap();
        let mut seen = [0u8; 64];
        let _ = stream.read(&mut seen).unwrap();
        // The connection stays open (keep-alive) with nothing in flight.
        assert!(stop.wait_idle(Duration::from_secs(2)));
        stop.shutdown();
    }

    #[test]
    fn keep_alive_serves_two_requests_on_one_connection() {
        let (addr, stop) = start(None);
        let mut stream = TcpStream::connect(addr).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        let one = "GET /api/one HTTP/1.1\r\nHost: t\r\n\r\n";
        let two = "GET /api/two HTTP/1.1\r\nHost: t\r\nConnection: close\r\n\r\n";
        stream.write_all(one.as_bytes()).unwrap();
        stream.write_all(two.as_bytes()).unwrap();
        let mut out = String::new();
        let _ = stream.read_to_string(&mut out);
        assert_eq!(out.matches("HTTP/1.1 200").count(), 2);
        assert!(out.contains("/api/one") && out.contains("/api/two"));
        stop.shutdown();
    }

    /// Serves one fixed response per path, for header and limit tests.
    fn start_with(
        limits: Limits,
        handler: impl SharedHandler + 'static,
    ) -> (SocketAddr, ShutdownHandle) {
        let server = Server::bind_shared("127.0.0.1:0".parse().unwrap(), handler)
            .unwrap()
            .with_limits(limits);
        let addr = server.local_addr().unwrap();
        let stop = server.shutdown_handle().unwrap();
        std::thread::spawn(move || server.run().unwrap());
        (addr, stop)
    }

    fn get(addr: SocketAddr, path: &str) -> String {
        exchange(
            addr,
            &format!("GET {path} HTTP/1.1\r\nHost: t\r\nConnection: close\r\n\r\n"),
        )
    }

    #[test]
    fn a_handler_header_is_sent_on_every_body_kind_and_replaces_defaults() {
        let (addr, stop) = start_with(Limits::default(), |request: &Request<'_>| {
            let response = match request.target {
                "/json" => Response::json(StatusCode::OK, b"{}".to_vec()),
                "/stream" => Response::stream("text/event-stream", std::iter::once(b"x".to_vec())),
                "/deferred" => Response::deferred(|| (StatusCode::OK, b"{}".to_vec())),
                // A 401 normally says `WWW-Authenticate: Bearer`.
                _ => Response::json(StatusCode::UNAUTHORIZED, Vec::new()),
            };
            let response = response
                .with_header("MCP-Protocol-Version", "2026-07-28")
                .unwrap();
            if request.target == "/challenge" {
                response
                    .with_header(
                        "WWW-Authenticate",
                        r#"Bearer resource_metadata="https://x/.well-known/oauth-protected-resource""#,
                    )
                    .unwrap()
            } else {
                response
            }
        });
        for path in ["/json", "/stream", "/deferred"] {
            let out = get(addr, path);
            assert_eq!(status(&out), 200, "{path}");
            assert!(
                out.contains("MCP-Protocol-Version: 2026-07-28\r\n"),
                "{path}: {out}"
            );
        }
        let out = get(addr, "/challenge");
        assert_eq!(status(&out), 401);
        assert!(
            out.contains(r#"WWW-Authenticate: Bearer resource_metadata="https://x/"#),
            "{out}"
        );
        assert_eq!(
            out.matches("WWW-Authenticate").count(),
            1,
            "replaced, not repeated: {out}"
        );
        // Without an override the default challenge stays.
        let out = get(addr, "/plain-401");
        assert!(out.contains("WWW-Authenticate: Bearer\r\n"), "{out}");
        stop.shutdown();
    }

    #[test]
    fn with_header_refuses_injection_and_the_servers_own_headers() {
        let ok = || Response::json(StatusCode::OK, Vec::new());
        for (name, value) in [
            ("X-A", "v\r\nSet-Cookie: pwned=1"),
            ("X-A\r\nX-B", "v"),
            ("", "v"),
            ("bad name", "v"),
        ] {
            assert!(
                matches!(ok().with_header(name, value), Err(HeaderError::Invalid(_))),
                "{name:?}: {value:?}"
            );
        }
        for name in ["Content-Length", "transfer-encoding", "CONNECTION"] {
            assert!(
                matches!(ok().with_header(name, "x"), Err(HeaderError::Reserved(_))),
                "{name}"
            );
        }
        // A later call replaces an earlier one of the same name.
        let r = ok()
            .with_header("X-A", "1")
            .unwrap()
            .with_header("x-a", "2")
            .unwrap();
        assert_eq!(r.headers.get("X-A"), Some("2"));
        assert_eq!(r.headers.len(), 1);
    }

    #[test]
    fn limits_apply_to_body_size_and_connection_count() {
        let limits = Limits {
            max_connections: 1,
            max_body_bytes: 8,
            idle_timeout: Duration::from_secs(5),
        };
        let (addr, stop) = start_with(limits, |_: &Request<'_>| {
            Response::json(StatusCode::OK, b"{}".to_vec())
        });
        // Over the body limit: refused before the body is read.
        let big = exchange(
            addr,
            "POST /x HTTP/1.1\r\nHost: t\r\nContent-Length: 9\r\nConnection: close\r\n\r\n",
        );
        assert_eq!(status(&big), 413);
        let small = exchange(
            addr,
            "POST /x HTTP/1.1\r\nHost: t\r\nContent-Length: 8\r\nConnection: close\r\n\r\n12345678",
        );
        assert_eq!(status(&small), 200);

        // One idle connection fills the pool; the next is answered 503.
        let _held = TcpStream::connect(addr).unwrap();
        std::thread::sleep(Duration::from_millis(200));
        let refused = get(addr, "/x");
        assert_eq!(status(&refused), 503, "{refused}");
        stop.shutdown();
    }

    #[test]
    fn an_idle_connection_is_closed_after_the_idle_timeout() {
        let limits = Limits {
            idle_timeout: Duration::from_millis(200),
            ..Limits::default()
        };
        let (addr, stop) = start_with(limits, |_: &Request<'_>| {
            Response::json(StatusCode::OK, Vec::new())
        });
        let mut stream = TcpStream::connect(addr).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let started = std::time::Instant::now();
        let mut buf = [0u8; 16];
        // The server hangs up on a client that never sends a request.
        assert_eq!(stream.read(&mut buf).unwrap_or(0), 0);
        assert!(started.elapsed() < Duration::from_secs(3));
        stop.shutdown();
    }

    #[test]
    fn a_shared_handler_serves_requests_concurrently() {
        // Each request waits until two are inside the handler at once, which
        // is impossible if requests were serialised behind one lock.
        let inside = Arc::new((Mutex::new(0usize), std::sync::Condvar::new()));
        let gate = Arc::clone(&inside);
        let (addr, stop) = start_with(Limits::default(), move |_: &Request<'_>| {
            let (count, changed) = &*gate;
            let mut n = count.lock().unwrap();
            *n += 1;
            changed.notify_all();
            let (n, timeout) = changed
                .wait_timeout_while(n, Duration::from_secs(5), |n| *n < 2)
                .unwrap();
            let both = *n >= 2 && !timeout.timed_out();
            Response::json(StatusCode::OK, format!("{{\"both\":{both}}}").into_bytes())
        });
        let a = std::thread::spawn(move || get(addr, "/a"));
        let b = std::thread::spawn(move || get(addr, "/b"));
        for out in [a.join().unwrap(), b.join().unwrap()] {
            assert!(out.ends_with(r#"{"both":true}"#), "{out}");
        }
        stop.shutdown();
    }

    /// Sets a flag when dropped, to see when the server lets go of a stream.
    struct Endless(Arc<AtomicBool>);

    impl Iterator for Endless {
        type Item = Vec<u8>;
        fn next(&mut self) -> Option<Vec<u8>> {
            std::thread::sleep(Duration::from_millis(10));
            Some(b": ping\n\n".to_vec())
        }
    }

    impl Drop for Endless {
        fn drop(&mut self) {
            self.0.store(true, Ordering::SeqCst);
        }
    }

    #[test]
    fn a_stream_is_dropped_once_the_client_goes_away() {
        let dropped = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&dropped);
        let (addr, stop) = start_with(Limits::default(), move |_: &Request<'_>| {
            Response::stream("text/event-stream", Endless(Arc::clone(&flag)))
        });
        let mut stream = TcpStream::connect(addr).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        stream
            .write_all(b"GET /s HTTP/1.1\r\nHost: t\r\n\r\n")
            .unwrap();
        let mut buf = [0u8; 64];
        assert!(stream.read(&mut buf).unwrap() > 0, "the stream started");
        assert!(
            !dropped.load(Ordering::SeqCst),
            "still open while the client reads"
        );
        drop(stream);
        // The next write to the closed peer fails and ends the connection;
        // a stream producer sees this as its iterator being dropped.
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while !dropped.load(Ordering::SeqCst) && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(
            dropped.load(Ordering::SeqCst),
            "the stream was never dropped"
        );
        stop.shutdown();
    }

    // ---- accept wrapper ----------------------------------------------------

    /// A toy "cipher": every byte is XORed with a key in both directions,
    /// after a one-byte hello the wrapper must read first (the "handshake").
    struct Xor(TcpStream);

    const HELLO: u8 = 0xA5;
    const KEY: u8 = 0x5A;

    impl Read for Xor {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let n = self.0.read(buf)?;
            buf[..n].iter_mut().for_each(|b| *b ^= KEY);
            Ok(n)
        }
    }

    impl Write for Xor {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            let masked: Vec<u8> = buf.iter().map(|b| b ^ KEY).collect();
            self.0.write_all(&masked)?;
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            self.0.flush()
        }
    }

    fn handshake(mut stream: TcpStream) -> io::Result<Box<dyn Conn>> {
        let mut hello = [0u8; 1];
        stream.read_exact(&mut hello)?;
        if hello[0] != HELLO {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "bad hello"));
        }
        Ok(Box::new(Xor(stream)))
    }

    fn start_wrapped(
        limits: Limits,
        wrapper: impl Fn(TcpStream) -> io::Result<Box<dyn Conn>> + Send + Sync + 'static,
    ) -> (SocketAddr, ShutdownHandle) {
        let server = Server::bind_shared("127.0.0.1:0".parse().unwrap(), |r: &Request<'_>| {
            Response::json(StatusCode::OK, r.body.to_vec())
        })
        .unwrap()
        .with_limits(limits)
        .with_accept_wrapper(wrapper);
        let addr = server.local_addr().unwrap();
        let stop = server.shutdown_handle().unwrap();
        std::thread::spawn(move || server.run().unwrap());
        (addr, stop)
    }

    /// Read until the server closes, or the timeout; returns what arrived.
    fn read_all(stream: &mut TcpStream) -> io::Result<Vec<u8>> {
        stream.set_read_timeout(Some(Duration::from_secs(5)))?;
        let mut out = Vec::new();
        stream.read_to_end(&mut out)?;
        Ok(out)
    }

    #[test]
    fn a_wrapped_connection_serves_http_over_the_wrapper() {
        let (addr, stop) = start_wrapped(Limits::default(), handshake);
        let mut stream = TcpStream::connect(addr).unwrap();
        let request = b"POST /echo HTTP/1.1\r\nHost: t\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello";
        let mut wire = vec![HELLO];
        wire.extend(request.iter().map(|b| b ^ KEY));
        stream.write_all(&wire).unwrap();
        let raw = read_all(&mut stream).unwrap();
        let text = String::from_utf8(raw.iter().map(|b| b ^ KEY).collect()).unwrap();
        assert_eq!(status(&text), 200, "{text}");
        assert!(text.ends_with("hello"), "{text}");
        stop.shutdown();
    }

    #[test]
    fn a_failed_or_panicking_wrapper_closes_the_connection_and_frees_its_slot() {
        // One slot: if a failed handshake kept it, nothing after would be served.
        let limits = Limits {
            max_connections: 1,
            ..Limits::default()
        };
        let (addr, stop) = start_wrapped(limits, |stream| {
            let mut peek = [0u8; 1];
            stream.peek(&mut peek)?;
            if peek[0] == b'!' {
                panic!("wrapper panics on purpose");
            }
            handshake(stream)
        });
        for bad in *b"?!" {
            for _ in 0..3 {
                let mut stream = TcpStream::connect(addr).unwrap();
                stream.write_all(&[bad]).unwrap();
                // Closed, with no bytes (a reset when unread input was left).
                assert!(
                    read_all(&mut stream).map_or(true, |bytes| bytes.is_empty()),
                    "a refused handshake gets no bytes, only a close"
                );
            }
        }
        let mut stream = TcpStream::connect(addr).unwrap();
        let mut wire = vec![HELLO];
        wire.extend(
            b"GET /x HTTP/1.1\r\nHost: t\r\nConnection: close\r\n\r\n"
                .iter()
                .map(|b| b ^ KEY),
        );
        stream.write_all(&wire).unwrap();
        let raw = read_all(&mut stream).unwrap();
        let text = String::from_utf8(raw.iter().map(|b| b ^ KEY).collect()).unwrap();
        assert_eq!(status(&text), 200, "{text}");
        stop.shutdown();
    }

    #[test]
    fn a_stalled_handshake_is_cut_off_at_the_idle_timeout() {
        let limits = Limits {
            idle_timeout: Duration::from_millis(200),
            ..Limits::default()
        };
        let (addr, stop) = start_wrapped(limits, handshake);
        let mut stream = TcpStream::connect(addr).unwrap();
        let started = Instant::now();
        // Say nothing: the wrapper's read must time out and close the socket.
        assert!(read_all(&mut stream).unwrap().is_empty());
        assert!(started.elapsed() < Duration::from_secs(3));
        stop.shutdown();
    }

    #[test]
    fn a_dripping_handshake_is_cut_off_at_the_total_deadline_and_frees_its_slot() {
        // Per-read idle time is long, so only the total deadline can cut this.
        let limits = Limits {
            max_connections: 1,
            idle_timeout: Duration::from_secs(30),
            ..Limits::default()
        };
        let server = Server::bind_shared("127.0.0.1:0".parse().unwrap(), |r: &Request<'_>| {
            Response::json(StatusCode::OK, r.body.to_vec())
        })
        .unwrap()
        .with_limits(limits)
        .with_handshake_timeout(Duration::from_millis(500))
        .with_accept_wrapper(|mut stream: TcpStream| {
            // A "handshake" needing 20 bytes, each read well inside idle time.
            let mut hello = [0u8; 20];
            stream.read_exact(&mut hello)?;
            handshake_ok(stream)
        });
        let addr = server.local_addr().unwrap();
        let stop = server.shutdown_handle().unwrap();
        std::thread::spawn(move || server.run().unwrap());

        let mut stream = TcpStream::connect(addr).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_millis(50)))
            .unwrap();
        let started = Instant::now();
        let mut closed = false;
        // Drip one byte per ~100 ms (20 bytes would take 2 s) until cut off.
        for _ in 0..50 {
            if stream.write_all(&[0]).is_err() {
                closed = true;
                break;
            }
            let mut b = [0u8; 1];
            match stream.read(&mut b) {
                Ok(0) => {
                    closed = true;
                    break;
                }
                Err(e) if e.kind() == io::ErrorKind::ConnectionReset => {
                    closed = true;
                    break;
                }
                _ => {}
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let elapsed = started.elapsed();
        assert!(closed, "the dripping client was never cut off");
        assert!(
            elapsed >= Duration::from_millis(400) && elapsed < Duration::from_millis(1800),
            "cut at the 500 ms deadline, not earlier or at 20 drips: {elapsed:?}"
        );
        // The single slot is free again: a normal client is served.
        // The cut thread may still be unwinding, so poll for up to 2 s.
        let polling = Instant::now();
        let last = loop {
            let mut good = TcpStream::connect(addr).unwrap();
            let mut wire = vec![0u8; 20];
            wire.extend_from_slice(b"GET /x HTTP/1.1\r\nHost: t\r\nConnection: close\r\n\r\n");
            good.write_all(&wire).unwrap();
            let text = String::from_utf8(read_all(&mut good).unwrap_or_default()).unwrap();
            if text.starts_with("HTTP/1.1 200") || polling.elapsed() > Duration::from_secs(2) {
                break text;
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        assert_eq!(status(&last), 200, "{last}");
        stop.shutdown();
    }

    #[test]
    fn a_wrapper_that_returns_ok_after_the_deadline_is_closed_deterministically() {
        let server = Server::bind_shared("127.0.0.1:0".parse().unwrap(), |r: &Request<'_>| {
            Response::json(StatusCode::OK, r.body.to_vec())
        })
        .unwrap()
        .with_handshake_timeout(Duration::from_millis(100))
        .with_accept_wrapper(|stream| {
            // Ignores the shutdown and finishes late, successfully.
            std::thread::sleep(Duration::from_millis(500));
            handshake_ok(stream)
        });
        let addr = server.local_addr().unwrap();
        let stop = server.shutdown_handle().unwrap();
        std::thread::spawn(move || server.run().unwrap());
        let mut stream = TcpStream::connect(addr).unwrap();
        let _ = stream.write_all(b"GET /x HTTP/1.1\r\nHost: t\r\nConnection: close\r\n\r\n");
        let raw = read_all(&mut stream).unwrap_or_default();
        assert!(raw.is_empty(), "late wrapper must not serve: {raw:?}");
        stop.shutdown();
    }

    #[test]
    fn a_zero_handshake_timeout_is_raised_to_one_millisecond() {
        let server = Server::bind_shared("127.0.0.1:0".parse().unwrap(), |_: &Request<'_>| {
            Response::json(StatusCode::OK, Vec::new())
        })
        .unwrap()
        .with_handshake_timeout(Duration::ZERO);
        assert_eq!(server.handshake_timeout, Some(Duration::from_millis(1)));
    }

    fn handshake_ok(stream: TcpStream) -> io::Result<Box<dyn Conn>> {
        Ok(Box::new(stream))
    }

    #[test]
    fn a_wrapper_that_finishes_in_time_is_unaffected_by_the_deadline() {
        let server = Server::bind_shared("127.0.0.1:0".parse().unwrap(), |r: &Request<'_>| {
            Response::json(StatusCode::OK, r.body.to_vec())
        })
        .unwrap()
        .with_handshake_timeout(Duration::from_millis(200))
        .with_accept_wrapper(handshake_ok);
        let addr = server.local_addr().unwrap();
        let stop = server.shutdown_handle().unwrap();
        std::thread::spawn(move || server.run().unwrap());
        // Idle well past the deadline after the wrapper returned.
        let mut stream = TcpStream::connect(addr).unwrap();
        std::thread::sleep(Duration::from_millis(500));
        stream
            .write_all(b"GET /x HTTP/1.1\r\nHost: t\r\nConnection: close\r\n\r\n")
            .unwrap();
        let text = String::from_utf8(read_all(&mut stream).unwrap()).unwrap();
        assert_eq!(status(&text), 200, "{text}");
        stop.shutdown();
    }

    #[test]
    fn a_cut_handshake_frees_its_slot_while_the_wrapper_is_still_blocked() {
        // On Windows a read blocked when the socket is shut down is not woken;
        // a wrapper that ignores the cut for 3 s stands in for one.
        let server = Server::bind_shared("127.0.0.1:0".parse().unwrap(), |r: &Request<'_>| {
            Response::json(StatusCode::OK, r.body.to_vec())
        })
        .unwrap()
        .with_limits(Limits {
            max_connections: 1,
            ..Limits::default()
        })
        .with_handshake_timeout(Duration::from_millis(200))
        .with_accept_wrapper(|stream: TcpStream| {
            let mut first = [0u8; 1];
            stream.peek(&mut first)?;
            if first[0] == b'S' {
                std::thread::sleep(Duration::from_secs(3));
            }
            handshake_ok(stream)
        });
        let addr = server.local_addr().unwrap();
        let stop = server.shutdown_handle().unwrap();
        std::thread::spawn(move || server.run().unwrap());

        let mut stuck = TcpStream::connect(addr).unwrap();
        stuck.write_all(b"S").unwrap();
        let started = Instant::now();
        let last = loop {
            let mut good = TcpStream::connect(addr).unwrap();
            good.write_all(b"GET /x HTTP/1.1\r\nHost: t\r\nConnection: close\r\n\r\n")
                .unwrap();
            let text = String::from_utf8(read_all(&mut good).unwrap_or_default()).unwrap();
            if text.starts_with("HTTP/1.1 200") || started.elapsed() > Duration::from_secs(2) {
                break text;
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        assert!(
            last.starts_with("HTTP/1.1 200"),
            "slot still held: {last:?}"
        );
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "{:?}",
            started.elapsed()
        );
        drop(stuck);
        stop.shutdown();
    }

    #[test]
    fn a_slot_is_given_back_once() {
        let active = Arc::new(AtomicUsize::new(1));
        let slot = Slot::new(Arc::clone(&active));
        slot.release();
        slot.release();
        drop(slot);
        assert_eq!(active.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn without_a_wrapper_the_connection_is_the_bare_socket() {
        let (addr, stop) = start_with(Limits::default(), |r: &Request<'_>| {
            Response::json(StatusCode::OK, r.body.to_vec())
        });
        let raw = exchange(
            addr,
            "POST /echo HTTP/1.1\r\nHost: t\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello",
        );
        assert_eq!(status(&raw), 200, "{raw}");
        assert!(raw.ends_with("hello"));
        stop.shutdown();
    }
}

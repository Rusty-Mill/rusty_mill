//! A matcher-driven HTTP/1.1 mock server with the call shape of the
//! `wiremock` crate (`MockServer`, `Mock::given(..).and(..).respond_with(..)
//! .expect(n).mount(&server)`), so test suites can move off `wiremock` and
//! its tokio runtime by changing imports.
//!
//! Each connection is served by a plain OS thread: no runtime of its own, so
//! it works under `tokio`, `rusty_tokio` or no runtime at all. The `async fn`s
//! only mirror the original signatures and never yield. A request that no
//! mounted mock matches gets an empty `404`. The first matching, not yet
//! exhausted mock wins. Expectations set with [`Mock::expect`] are checked by
//! [`MockServer::verify`] and when the server is dropped.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::Duration;

use serde::Serialize;
use serde_json::Value;

const MAX_HEAD: usize = 1 << 20;
const MAX_BODY: usize = 64 << 20;
const IO_TIMEOUT: Duration = Duration::from_secs(30);

/// Live connection workers: their sockets (shut down on drop to unblock
/// reads) and join handles.
#[derive(Default)]
struct Workers(Vec<(TcpStream, thread::JoinHandle<()>)>);

/// An HTTP method, as sent on the request line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Method(String);

impl Method {
    /// The method token, e.g. `"POST"`.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The request target, kept raw (no percent-decoding or dot-segment removal).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Url(String);

impl Url {
    /// The path, without the query string.
    pub fn path(&self) -> &str {
        self.0.split_once('?').map_or(&self.0, |(p, _)| p)
    }

    /// The percent-decoded query parameters, in order.
    pub fn query_pairs(&self) -> impl Iterator<Item = (String, String)> + '_ {
        self.query()
            .unwrap_or("")
            .split('&')
            .filter(|kv| !kv.is_empty())
            .map(|kv| {
                let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
                (decode(k), decode(v))
            })
    }

    /// The raw query string, if any.
    pub fn query(&self) -> Option<&str> {
        self.0.split_once('?').map(|(_, q)| q)
    }
}

/// Request headers: name/value pairs in arrival order.
#[derive(Debug, Clone, Default)]
pub struct Headers(Vec<(String, String)>);

impl Headers {
    /// The first value of header `name` (case-insensitive).
    pub fn get(&self, name: &str) -> Option<&str> {
        self.iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v)
    }

    /// All name/value pairs in arrival order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.0.iter().map(|(k, v)| (k.as_str(), v.as_str()))
    }
}

/// A request received by the server.
#[derive(Debug, Clone)]
pub struct Request {
    /// The request method.
    pub method: Method,
    /// The request target.
    pub url: Url,
    /// The request headers.
    pub headers: Headers,
    /// The request body (chunked bodies are decoded).
    pub body: Vec<u8>,
}

impl Request {
    /// The first header named `name` (case-insensitive).
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name)
    }
}

/// A request predicate. Any `Fn(&Request) -> bool` is a matcher too.
pub trait Match: Send + Sync + 'static {
    /// Whether `request` satisfies this matcher.
    fn matches(&self, request: &Request) -> bool;
}

impl<F: Fn(&Request) -> bool + Send + Sync + 'static> Match for F {
    fn matches(&self, request: &Request) -> bool {
        self(request)
    }
}

struct Pred(Box<dyn Fn(&Request) -> bool + Send + Sync>);

impl Match for Pred {
    fn matches(&self, request: &Request) -> bool {
        (self.0)(request)
    }
}

fn pred(f: impl Fn(&Request) -> bool + Send + Sync + 'static) -> Pred {
    Pred(Box::new(f))
}

fn json_body(request: &Request) -> Option<Value> {
    serde_json::from_slice(&request.body).ok()
}

/// Matches the request method exactly.
pub fn method(m: impl Into<String>) -> impl Match {
    let m = m.into();
    pred(move |r| r.method.0 == m)
}

/// Matches the request path exactly (raw, as sent).
pub fn path(p: impl Into<String>) -> impl Match {
    let p = p.into();
    pred(move |r| r.url.path() == p)
}

/// Matches when a header `name` (case-insensitive) has exactly `value`.
pub fn header(name: impl Into<String>, value: impl Into<String>) -> impl Match {
    let (name, value) = (name.into(), value.into());
    pred(move |r| {
        r.headers
            .iter()
            .any(|(k, v)| k.eq_ignore_ascii_case(&name) && v == value)
    })
}

/// Matches when query parameter `key` has the (percent-decoded) `value`.
pub fn query_param(key: impl Into<String>, value: impl Into<String>) -> impl Match {
    let (key, value): (String, String) = (key.into(), value.into());
    pred(move |r| r.url.query_pairs().any(|(k, v)| k == key && v == value))
}

/// Matches when the body parses as JSON equal to `expected`.
pub fn body_json<T: Serialize>(expected: T) -> impl Match {
    let expected = serde_json::to_value(expected).expect("serialize expected body");
    pred(move |r| json_body(r).is_some_and(|b| b == expected))
}

/// Matches when the JSON body contains `expected`: every object key in
/// `expected` is present with a matching value; other values (arrays
/// included) must be equal.
pub fn body_partial_json<T: Serialize>(expected: T) -> impl Match {
    let expected = serde_json::to_value(expected).expect("serialize expected body");
    pred(move |r| json_body(r).is_some_and(|b| contains(&b, &expected)))
}

/// Matches when the body, read as text, contains `needle`.
pub fn body_string_contains(needle: impl Into<String>) -> impl Match {
    let needle = needle.into();
    pred(move |r| String::from_utf8_lossy(&r.body).contains(&needle))
}

/// Matches an `Authorization: Basic` header for `user`/`password`.
pub fn basic_auth(user: impl AsRef<str>, password: impl AsRef<str>) -> impl Match {
    let want = format!(
        "Basic {}",
        base64(format!("{}:{}", user.as_ref(), password.as_ref()).as_bytes())
    );
    pred(move |r| r.header("authorization") == Some(want.as_str()))
}

fn contains(actual: &Value, expected: &Value) -> bool {
    match (actual, expected) {
        (Value::Object(a), Value::Object(e)) => e
            .iter()
            .all(|(k, ev)| a.get(k).is_some_and(|av| contains(av, ev))),
        _ => actual == expected,
    }
}

fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |c: u8| (c as char).to_digit(16);
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < b.len() && hex(b[i + 1]).zip(hex(b[i + 2])).is_some() => {
                out.push((hex(b[i + 1]).unwrap_or(0) * 16 + hex(b[i + 2]).unwrap_or(0)) as u8);
                i += 2;
            }
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn base64(input: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in input.chunks(3) {
        let n = (u32::from(c[0]) << 16)
            | (u32::from(*c.get(1).unwrap_or(&0)) << 8)
            | u32::from(*c.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= c.len() {
                out.push(T[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// A canned response.
#[derive(Debug, Clone)]
pub struct ResponseTemplate {
    status: u16,
    headers: BTreeMap<String, String>,
    body: Vec<u8>,
    delay: Duration,
}

impl ResponseTemplate {
    /// A response with `status` and an empty body.
    pub fn new(status: u16) -> Self {
        Self {
            status,
            headers: BTreeMap::new(),
            body: Vec::new(),
            delay: Duration::ZERO,
        }
    }

    /// Sets a JSON body and `Content-Type: application/json`.
    pub fn set_body_json<T: Serialize>(self, body: T) -> Self {
        let bytes = serde_json::to_vec(&body).expect("serialize response body");
        self.set_body_raw(bytes, "application/json")
    }

    /// Sets a text body and `Content-Type: text/plain`.
    pub fn set_body_string(self, body: impl Into<String>) -> Self {
        self.set_body_raw(body.into().into_bytes(), "text/plain")
    }

    /// Sets a body and its content type.
    pub fn set_body_raw(mut self, body: impl Into<Vec<u8>>, mime: &str) -> Self {
        self.body = body.into();
        self.headers.insert("content-type".into(), mime.into());
        self
    }

    /// Sets (replacing) a response header.
    pub fn insert_header(mut self, name: &str, value: &str) -> Self {
        self.headers.insert(name.to_ascii_lowercase(), value.into());
        self
    }

    /// Waits `delay` before writing the response.
    pub fn set_delay(mut self, delay: Duration) -> Self {
        self.delay = delay;
        self
    }
}

struct Mounted {
    matchers: Vec<Box<dyn Match>>,
    response: ResponseTemplate,
    expect: Option<u64>,
    max: Option<u64>,
    hits: u64,
}

impl Mounted {
    fn live(&self, r: &Request) -> bool {
        self.max.is_none_or(|m| self.hits < m) && self.matchers.iter().all(|m| m.matches(r))
    }
}

/// A mock under construction: matchers, a response and optional limits.
pub struct Mock {
    matchers: Vec<Box<dyn Match>>,
    response: Option<ResponseTemplate>,
    expect: Option<u64>,
    max: Option<u64>,
}

impl Mock {
    /// Starts a mock with its first matcher.
    pub fn given(m: impl Match) -> Self {
        Self {
            matchers: vec![Box::new(m)],
            response: None,
            expect: None,
            max: None,
        }
    }

    /// Adds a matcher; all must match.
    pub fn and(mut self, m: impl Match) -> Self {
        self.matchers.push(Box::new(m));
        self
    }

    /// Sets the response to answer with.
    pub fn respond_with(mut self, r: ResponseTemplate) -> Self {
        self.response = Some(r);
        self
    }

    /// Requires exactly `n` matching requests, checked on verify and drop.
    pub fn expect(mut self, n: u64) -> Self {
        self.expect = Some(n);
        self
    }

    /// Stops matching after `n` requests, so later mocks take over.
    pub fn up_to_n_times(mut self, n: u64) -> Self {
        self.max = Some(n);
        self
    }

    /// Registers the mock on `server`.
    pub async fn mount(self, server: &MockServer) {
        let response = self.response.expect("Mock needs respond_with before mount");
        lock(&server.state).mocks.push(Mounted {
            matchers: self.matchers,
            response,
            expect: self.expect,
            max: self.max,
            hits: 0,
        });
    }
}

#[derive(Default)]
struct State {
    mocks: Vec<Mounted>,
    requests: Vec<Request>,
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(|e| e.into_inner())
}

/// A mock HTTP server on a random loopback port.
pub struct MockServer {
    addr: SocketAddr,
    state: Arc<Mutex<State>>,
    stop: Arc<AtomicBool>,
    workers: Arc<Mutex<Workers>>,
    accept: Option<thread::JoinHandle<()>>,
}

impl MockServer {
    /// Binds `127.0.0.1:0` and starts serving.
    pub async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock listener");
        let addr = listener.local_addr().expect("mock listener address");
        let state = Arc::new(Mutex::new(State::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let workers = Arc::new(Mutex::new(Workers::default()));
        let (st, sp, wk) = (state.clone(), stop.clone(), workers.clone());
        let accept = thread::spawn(move || {
            for stream in listener.incoming() {
                if sp.load(Ordering::SeqCst) {
                    return;
                }
                let Ok(stream) = stream else { continue };
                let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
                let _ = stream.set_write_timeout(Some(IO_TIMEOUT));
                let (st, sp) = (st.clone(), sp.clone());
                let mut w = wk.lock().unwrap_or_else(|e| e.into_inner());
                // Reap finished workers so their socket clones are released.
                let (done, live): (Vec<_>, Vec<_>) =
                    w.0.drain(..).partition(|(_, h)| h.is_finished());
                w.0 = live;
                for (_, h) in done {
                    let _ = h.join();
                }
                if let Ok(c) = stream.try_clone() {
                    w.0.push((c, thread::spawn(move || serve(stream, &st, &sp))));
                }
            }
        });
        Self {
            addr,
            state,
            stop,
            workers,
            accept: Some(accept),
        }
    }

    /// The base URL, `http://127.0.0.1:{port}`.
    pub fn uri(&self) -> String {
        format!("http://{}", self.addr)
    }

    /// Every request received so far, in arrival order.
    pub async fn received_requests(&self) -> Option<Vec<Request>> {
        Some(lock(&self.state).requests.clone())
    }

    /// Removes all mocks and recorded requests.
    pub async fn reset(&self) {
        let mut s = lock(&self.state);
        s.mocks.clear();
        s.requests.clear();
    }

    /// Panics if any mock's [`Mock::expect`] count was not met.
    pub async fn verify(&self) {
        self.check();
    }

    fn check(&self) {
        let s = lock(&self.state);
        let bad: Vec<String> = s
            .mocks
            .iter()
            .enumerate()
            .filter(|(_, m)| m.expect.is_some_and(|n| n != m.hits))
            .map(|(i, m)| format!("mock #{i}: expected {:?} calls, got {}", m.expect, m.hits))
            .collect();
        drop(s);
        assert!(bad.is_empty(), "unmet expectations: {}", bad.join("; "));
    }
}

impl Drop for MockServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(self.addr); // wake the accept loop
        if let Some(h) = self.accept.take() {
            let _ = h.join();
        }
        let mut w = std::mem::take(&mut *self.workers.lock().unwrap_or_else(|e| e.into_inner()));
        for (s, _) in &w.0 {
            let _ = s.shutdown(Shutdown::Both); // unblock reads and writes
        }
        for (_, h) in w.0.drain(..) {
            let _ = h.join();
        }
        if !thread::panicking() {
            self.check();
        }
    }
}

fn serve(mut stream: TcpStream, state: &Mutex<State>, stop: &AtomicBool) {
    let Some(request) = read_request(&mut stream) else {
        let _ = stream.shutdown(Shutdown::Both);
        return;
    };
    let response = {
        let mut s = lock(state);
        s.requests.push(request.clone());
        match s.mocks.iter_mut().find(|m| m.live(&request)) {
            Some(m) => {
                m.hits += 1;
                m.response.clone()
            }
            None => ResponseTemplate::new(404),
        }
    };
    // Sleep in slices so dropping the server cuts a long delay short.
    let until = std::time::Instant::now() + response.delay;
    while !stop.load(Ordering::SeqCst) {
        let left = until.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() {
            break;
        }
        thread::sleep(left.min(Duration::from_millis(10)));
    }
    if stop.load(Ordering::SeqCst) {
        return;
    }
    let mut head = format!(
        "HTTP/1.1 {} {}\r\n",
        response.status,
        reason(response.status)
    );
    for (k, v) in &response.headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str(&format!(
        "content-length: {}\r\nconnection: close\r\n\r\n",
        response.body.len()
    ));
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(&response.body);
    let _ = stream.shutdown(Shutdown::Both);
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        201 => "Created",
        202 => "Accepted",
        204 => "No Content",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        408 => "Request Timeout",
        409 => "Conflict",
        429 => "Too Many Requests",
        500 => "Internal Server Error",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        _ => "Status",
    }
}

/// Reads one full request (head and body) so the client's write completes
/// before we respond and close; an early close surfaces as a connection
/// reset on Windows.
fn read_request(stream: &mut TcpStream) -> Option<Request> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    let end = loop {
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i + 4;
        }
        if buf.len() > MAX_HEAD {
            return None;
        }
        let n = stream.read(&mut chunk).ok().filter(|&n| n > 0)?;
        buf.extend_from_slice(&chunk[..n]);
    };
    let head = String::from_utf8_lossy(&buf[..end - 4]).into_owned();
    let mut lines = head.split("\r\n");
    let mut first = lines.next()?.split_whitespace();
    let (method, target) = (first.next()?.to_owned(), first.next()?.to_owned());
    let headers: Vec<(String, String)> = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_owned(), v.trim().to_owned()))
        .collect();
    let headers = Headers(headers);
    let get = |name: &str| headers.get(name);
    let mut rest = buf.split_off(end);
    let body = if get("transfer-encoding").is_some_and(|v| v.eq_ignore_ascii_case("chunked")) {
        read_chunked(stream, &mut rest)?
    } else {
        let want: usize = get("content-length")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        if want > MAX_BODY {
            return None;
        }
        while rest.len() < want {
            let n = stream.read(&mut chunk).ok().filter(|&n| n > 0)?;
            rest.extend_from_slice(&chunk[..n]);
        }
        rest.truncate(want);
        rest
    };
    Some(Request {
        method: Method(method),
        url: Url(target),
        headers,
        body,
    })
}

fn read_chunked(stream: &mut TcpStream, pending: &mut Vec<u8>) -> Option<Vec<u8>> {
    let mut body = Vec::new();
    loop {
        // One "<hex>[;ext]\r\n" size line, bounded.
        let line_end = loop {
            if let Some(i) = pending.windows(2).position(|w| w == b"\r\n") {
                break i;
            }
            if pending.len() > 1024 {
                return None;
            }
            fill(stream, pending)?;
        };
        let size_text = String::from_utf8_lossy(&pending[..line_end]).into_owned();
        let size = usize::from_str_radix(size_text.split(';').next()?.trim(), 16).ok()?;
        if size > MAX_BODY || body.len() + size > MAX_BODY {
            return None;
        }
        let data = line_end + 2;
        if size == 0 {
            // Trailers: either an immediate blank line or fields ending in one.
            loop {
                let rest = &pending[data..];
                if rest.starts_with(b"\r\n") || rest.windows(4).any(|w| w == b"\r\n\r\n") {
                    return Some(body);
                }
                if rest.len() > MAX_HEAD {
                    return None;
                }
                fill(stream, pending)?;
            }
        }
        let frame = data + size + 2;
        while pending.len() < frame {
            fill(stream, pending)?;
        }
        if &pending[data + size..frame] != b"\r\n" {
            return None;
        }
        body.extend_from_slice(&pending[data..data + size]);
        pending.drain(..frame);
    }
}

/// Appends one read from `stream` to `buf`; `None` on EOF or error.
fn fill(stream: &mut TcpStream, buf: &mut Vec<u8>) -> Option<()> {
    let mut chunk = [0u8; 8192];
    let n = stream.read(&mut chunk).ok().filter(|&n| n > 0)?;
    buf.extend_from_slice(&chunk[..n]);
    Some(())
}

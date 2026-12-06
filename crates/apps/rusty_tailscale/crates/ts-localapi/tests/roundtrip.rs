#![cfg(unix)]

//! End-to-end: serve the LocalAPI over a real Unix socket and drive it with
//! an HTTP/1.1 client, exactly as `ts-cli` does. A mock backend stands in for
//! the engine so the test is hermetic.
//!
//! The client below is hand-written bytes on purpose: it shares no code with
//! `rusty_http` (which the server uses), so the test proves wire interop with
//! a separate implementation rather than `rusty_http` talking to itself.

use std::path::PathBuf;
use std::sync::Mutex;

use rusty_tokio::io::{AsyncReadExt, AsyncWriteExt};
use rusty_tokio::net::UnixStream;
use ts_localapi::LocalBackend;
use ts_types::{MaskedPrefs, PingResult, Prefs, Status};

struct MockBackend {
    want_running: Mutex<bool>,
}

impl LocalBackend for MockBackend {
    async fn status(&self) -> Status {
        Status {
            version: "test".into(),
            backend_state: if *self.want_running.lock().unwrap() {
                "Running"
            } else {
                "Stopped"
            }
            .into(),
            ..Default::default()
        }
    }

    async fn edit_prefs(&self, masked: MaskedPrefs) -> Prefs {
        if let Some(w) = masked.want_running {
            *self.want_running.lock().unwrap() = w;
        }
        Prefs {
            want_running: *self.want_running.lock().unwrap(),
            ..Default::default()
        }
    }

    async fn ping(&self, ip: std::net::IpAddr) -> PingResult {
        PingResult {
            ip: ip.to_string(),
            node_ip: ip.to_string(),
            node_name: "mock".into(),
            latency_seconds: 0.001,
            ..Default::default()
        }
    }
}

/// One request/response over a fresh UDS connection (mirrors ts-cli's client).
///
/// Sends `Connection: close`, half-closes the write side so the server's
/// connection loop sees EOF after this one request, and reads to EOF, then checks the body against
/// the response's `Content-Length`, so a framing bug on the server shows up
/// as a length mismatch rather than a hang.
async fn request(socket: &PathBuf, method: &str, uri: &str, body: &[u8]) -> (u16, Vec<u8>) {
    let mut stream = UnixStream::connect(socket).await.unwrap();
    let head = format!(
        "{method} {uri} HTTP/1.1\r\nHost: local-tailscaled.sock\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes()).await.unwrap();
    stream.write_all(body).await.unwrap();
    stream.flush().await.unwrap();
    stream.shutdown().await.unwrap();

    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).await.unwrap();
    parse_response(&raw)
}

/// Splits a raw HTTP/1.1 response into its status code and body, asserting
/// the body matches the declared `Content-Length`.
fn parse_response(raw: &[u8]) -> (u16, Vec<u8>) {
    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .expect("response head terminator");
    let head = std::str::from_utf8(&raw[..split]).expect("ASCII response head");
    let body = raw[split + 4..].to_vec();

    let mut lines = head.split("\r\n");
    let status_line = lines.next().expect("status line");
    let mut parts = status_line.splitn(3, ' ');
    assert_eq!(parts.next(), Some("HTTP/1.1"), "status line: {status_line}");
    let code: u16 = parts
        .next()
        .expect("status code")
        .parse()
        .expect("numeric status");

    let content_length = lines
        .filter_map(|l| l.split_once(':'))
        .find(|(name, _)| name.trim().eq_ignore_ascii_case("content-length"))
        .map(|(_, v)| v.trim().parse::<usize>().expect("numeric Content-Length"))
        .expect("Content-Length header");
    assert_eq!(body.len(), content_length, "body length vs Content-Length");
    (code, body)
}

#[rusty_tokio::test]
async fn status_prefs_ping_over_uds() {
    let dir = std::env::temp_dir().join(format!("ts-localapi-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let socket = dir.join("localapi.sock");

    let backend = MockBackend {
        want_running: Mutex::new(true),
    };
    let serve_socket = socket.clone();
    rusty_tokio::spawn(async move {
        ts_localapi::serve(&serve_socket, backend).await.unwrap();
    });

    // Wait for the socket to appear.
    for _ in 0..50 {
        if socket.exists() {
            break;
        }
        rusty_tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }

    // GET status → Running.
    let (code, body) = request(&socket, "GET", "/localapi/v0/status", b"").await;
    assert_eq!(code, 200);
    let st: Status = serde_json::from_slice(&body).unwrap();
    assert_eq!(st.backend_state, "Running");

    // PATCH prefs down → prefs reflect WantRunning=false.
    let masked = serde_json::to_vec(&MaskedPrefs {
        want_running: Some(false),
    })
    .unwrap();
    let (code, body) = request(&socket, "PATCH", "/localapi/v0/prefs", &masked).await;
    assert_eq!(code, 200);
    let prefs: Prefs = serde_json::from_slice(&body).unwrap();
    assert!(!prefs.want_running);

    // Status now Stopped.
    let (_, body) = request(&socket, "GET", "/localapi/v0/status", b"").await;
    let st: Status = serde_json::from_slice(&body).unwrap();
    assert_eq!(st.backend_state, "Stopped");

    // POST ping → PingResult for the queried IP.
    let (code, body) = request(
        &socket,
        "POST",
        "/localapi/v0/ping?ip=100.64.0.2&type=disco",
        b"",
    )
    .await;
    assert_eq!(code, 200);
    let pr: PingResult = serde_json::from_slice(&body).unwrap();
    assert_eq!(pr.ip, "100.64.0.2");
    assert_eq!(pr.node_name, "mock");

    // Unknown route → 404.
    let (code, _) = request(&socket, "GET", "/nope", b"").await;
    assert_eq!(code, 404);

    let _ = std::fs::remove_dir_all(&dir);
}

//! The WebSocket listener (C56): the mux protocol over RFC 6455 binary frames
//! on `--wss`, behind the TLS listener's token and allowlist. The certificate
//! is the TLS test's throwaway one (its key is a test key).

#![cfg(target_os = "linux")]

use std::net::SocketAddr;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use rusty_mux_proto::{Features, Message, decode, encode};
use rusty_mux_script::token::{self, Tokens};
use rusty_mux_server::{Config, Sharing, Tls, serve_shared};
use rusty_tls::{AsyncTlsStream, TrustPolicy};

use rusty_tokio::io::{AsyncReadExt, AsyncWriteExt, TcpListener, TcpStream, UnixListener};
use rusty_tokio::sync::{mpsc, oneshot};
use rusty_tokio::{Builder, LocalOptions};

const CERT: &str = "MIIBlTCCATugAwIBAgIUNVCXzQ2FEC2YXUZSvYW3emOili0wCgYIKoZIzj0EAwIwFDESMBAGA1UEAwwJbG9jYWxob3N0MCAXDTI2MTExMzIxMDUwMVoYDzIxMjYxMDIwMjEwNTAxWjAUMRIwEAYDVQQDDAlsb2NhbGhvc3QwWTATBgcqhkjOPQIBBggqhkjOPQMBBwNCAASGBIhUN8Mhly8WdTpSksdLzUi0wz+clGPZsfzZyD7dFD9T7CvJQK3hp5wfwXMx41/9AwO1zAKomyfSZ3t/4nLEo2kwZzAdBgNVHQ4EFgQUdz4TCJsOC9W3ESAwqTBkw2vpuLUwHwYDVR0jBBgwFoAUdz4TCJsOC9W3ESAwqTBkw2vpuLUwDwYDVR0TAQH/BAUwAwEB/zAUBgNVHREEDTALgglsb2NhbGhvc3QwCgYIKoZIzj0EAwIDSAAwRQIhAM/uQE1htwBDUiTWpEzxPvFjWH7CUGDzIOpg3S+ILq5SAiA/2pdwmEPSIk0accKOYLRpcxeOQGWPugOzlJHK3rV74w==";
const KEY: &str = "MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQg+i39n8x4u+BcjKalH5jKPPeqGm3LgDG6fHidpE1ifRihRANCAASGBIhUN8Mhly8WdTpSksdLzUi0wz+clGPZsfzZyD7dFD9T7CvJQK3hp5wfwXMx41/9AwO1zAKomyfSZ3t/4nLE";

const TOKEN: [u8; token::LEN] = [7; token::LEN];
const PATIENCE: Duration = Duration::from_secs(20);

fn scratch() -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("rusty-mux-tls-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir(&dir).expect("scratch");
    dir
}

fn write(dir: &Path, name: &str, text: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, text).expect("write");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).expect("chmod");
    path
}

struct Server {
    addr: SocketAddr,
    stop: oneshot::Sender<()>,
    /// Kept open: the reload channel closing ends the server's reloader.
    _reload: mpsc::UnboundedSender<rusty_mux_server::Reload>,
}

/// A shared server with a WebSocket listener whose allowlist is `allow` and whose
/// token file says the token `laptop` is [`TOKEN`].
fn start(dir: &Path, allow: &str) -> Server {
    let pem = |label: &str, body: &str| {
        format!("-----BEGIN {label}-----\n{body}\n-----END {label}-----\n")
    };
    let cert = write(dir, "cert.pem", &pem("CERTIFICATE", CERT));
    let key = write(dir, "key.pem", &pem("PRIVATE KEY", KEY));
    let mut tokens = Tokens::default();
    tokens.create("laptop", &TOKEN).expect("token");
    let tokens = write(dir, "tokens", &tokens.text());
    let allow = write(dir, "allow", allow);
    let socket = dir.join("s.sock");
    let (reload, reloads) = mpsc::unbounded_channel();
    let (stop, stopped) = oneshot::channel::<()>();
    let (ready_tx, ready_rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let runtime = Builder::new_current_thread()
            .build_local(&LocalOptions::default())
            .expect("runtime");
        runtime.block_on(async move {
            let unix = UnixListener::bind(&socket).expect("bind");
            let tcp = TcpListener::bind("127.0.0.1:0").await.expect("bind tcp");
            let wss = TcpListener::bind("127.0.0.1:0").await.expect("bind wss");
            ready_tx
                .send(wss.local_addr().expect("addr"))
                .expect("ready");
            let tls = Tls::new(tcp, &cert, &key, tokens)
                .expect("tls")
                .websocket(wss);
            let config = Config {
                program: "/bin/sh".into(),
                args: Vec::new(),
                cwd: "/".into(),
                console_host: rusty_mux_server::ConsoleHost::default(),
                state_dir: None,
                protected: Default::default(),
                git_bases: Default::default(),
                park_after: None,
                controls: Default::default(),
                plugins: Default::default(),
                grapheme_clustering: false,
                config_file: None,
            };
            let sharing = Sharing {
                allow,
                tailnet: None,
                tls: Some(tls),
            };
            let _ = serve_shared(unix, config, sharing, reloads, async {
                let _ = stopped.await;
            })
            .await;
        });
    });
    Server {
        addr: ready_rx.recv_timeout(PATIENCE).expect("bound"),
        stop,
        _reload: reload,
    }
}

impl Server {
    fn finish(self, dir: &Path) {
        let _ = self.stop.send(());
        let _ = std::fs::remove_dir_all(dir);
    }
}

const UPGRADE: &str = "GET /mux HTTP/1.1\r\nHost: localhost\r\nUpgrade: websocket\r\n\
    Connection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\
    Sec-WebSocket-Version: 13\r\nSec-WebSocket-Protocol: rusty-mux\r\n\r\n";

type Conn = AsyncTlsStream<TcpStream>;

/// A masked client frame (`fin` set unless `more`).
fn frame(opcode: u8, payload: &[u8]) -> Vec<u8> {
    let mask = [0x37u8, 0xfa, 0x21, 0x3d];
    let mut out = vec![0x80 | opcode];
    match payload.len() {
        n if n < 126 => out.push(0x80 | n as u8),
        n => {
            out.push(0x80 | 126);
            out.extend_from_slice(&(n as u16).to_be_bytes());
        }
    }
    out.extend_from_slice(&mask);
    out.extend(payload.iter().enumerate().map(|(i, b)| b ^ mask[i % 4]));
    out
}

fn hello() -> Vec<u8> {
    let hello = Message::Hello {
        lazy_images: false,
        version: None,
        features: Features::CHECKPOINT_V6,
        resume: None,
        takeover: None,
    };
    encode(&hello).expect("encode")
}

/// Reads until `buf` holds `until`'s end; the bytes up to and with it.
async fn read_head(c: &mut Conn, buf: &mut Vec<u8>) -> Option<String> {
    loop {
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&buf[..i]).into_owned();
            buf.drain(..i + 4);
            return Some(head);
        }
        let mut chunk = [0u8; 4096];
        match c.read(&mut chunk).await {
            Ok(0) | Err(_) => return None,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
        }
    }
}

/// The next server frame: its opcode and payload; `None` at close or error.
async fn next_frame(c: &mut Conn, buf: &mut Vec<u8>) -> Option<(u8, Vec<u8>)> {
    loop {
        if buf.len() >= 2 {
            let (len, at) = match buf[1] & 0x7f {
                126 if buf.len() >= 4 => (u16::from_be_bytes([buf[2], buf[3]]) as usize, 4),
                126 => (usize::MAX, 0),
                n => (n as usize, 2),
            };
            if len != usize::MAX && buf.len() >= at + len {
                let out = (buf[0] & 0x0f, buf[at..at + len].to_vec());
                buf.drain(..at + len);
                return Some(out);
            }
        }
        let mut chunk = [0u8; 4096];
        match c.read(&mut chunk).await {
            Ok(0) | Err(_) => return None,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
        }
    }
}

/// Upgrades a fresh connection; `None` if the server refused or closed.
async fn open(addr: SocketAddr, request: &str) -> Option<(Conn, Vec<u8>, String)> {
    let tcp = TcpStream::connect(addr).await.ok()?;
    let mut c = AsyncTlsStream::new(tcp, "localhost", &TrustPolicy::DangerNoVerification).ok()?;
    c.write_all(request.as_bytes()).await.ok()?;
    let mut buf = Vec::new();
    let head = read_head(&mut c, &mut buf).await?;
    Some((c, buf, head))
}

fn run<T>(f: impl std::future::Future<Output = T>) -> T {
    Builder::new_current_thread()
        .build_local(&LocalOptions::default())
        .expect("runtime")
        .block_on(async {
            rusty_tokio::time::timeout(PATIENCE, f)
                .await
                .expect("in time")
        })
}

/// Opens, sends `first` as a frame and a Hello as another; the first
/// message the server sends back, or `None` if it closed instead.
fn hello_over_ws(addr: SocketAddr, first: &[u8]) -> Option<Message> {
    run(async {
        let (mut c, mut buf, head) = open(addr, UPGRADE).await?;
        assert!(head.starts_with("HTTP/1.1 101"), "{head}");
        assert!(head.contains("s3pPLMBiTxaQ9kYGzzhZRbK+xOo="), "{head}");
        assert!(head.contains("Sec-WebSocket-Protocol: rusty-mux"), "{head}");
        c.write_all(&frame(2, first)).await.ok()?;
        // Split across two frames: the carrier is a stream.
        let hello = hello();
        let (a, b) = hello.split_at(3);
        c.write_all(&frame(2, a)).await.ok()?;
        c.write_all(&frame(0, b)).await.ok()?;
        let mut bytes = Vec::new();
        while let Some((op, payload)) = next_frame(&mut c, &mut buf).await {
            if op != 2 {
                return None;
            }
            bytes.extend_from_slice(&payload);
            if let Some((message, _)) = decode(&bytes).ok().flatten() {
                return Some(message);
            }
        }
        None
    })
}

#[test]
fn the_catalog_is_served_over_a_websocket_to_a_listed_token() {
    let dir = scratch();
    let server = start(&dir, "token:laptop\n");
    assert!(matches!(
        hello_over_ws(server.addr, &TOKEN),
        Some(Message::Welcome { .. })
    ));
    server.finish(&dir);
}

#[test]
fn a_wrong_unlisted_or_missing_token_is_closed_over_a_websocket() {
    let dir = scratch();
    let server = start(&dir, "token:laptop\n");
    assert!(hello_over_ws(server.addr, &[8; token::LEN]).is_none());
    assert!(hello_over_ws(server.addr, &[]).is_none());
    server.finish(&dir);
    let dir = scratch();
    let server = start(&dir, "# nobody\n");
    assert!(hello_over_ws(server.addr, &TOKEN).is_none());
    server.finish(&dir);
}

#[test]
fn a_request_that_is_not_an_upgrade_is_refused() {
    let dir = scratch();
    let server = start(&dir, "token:laptop\n");
    let plain = "GET / HTTP/1.1\r\nHost: localhost\r\n\r\n";
    let refused = run(open(server.addr, plain)).map(|(_, _, head)| head);
    assert!(refused.is_some_and(|h| h.starts_with("HTTP/1.1 400")));
    let old = UPGRADE.replace("Version: 13", "Version: 8");
    assert!(run(open(server.addr, &old)).is_some_and(|(_, _, h)| h.starts_with("HTTP/1.1 400")));
    server.finish(&dir);
}

/// After a good upgrade and token, sends `bytes` raw and returns the close
/// code the server answers with.
fn close_code_after(addr: SocketAddr, bytes: &[u8]) -> Option<u16> {
    run(async {
        let (mut c, mut buf, _) = open(addr, UPGRADE).await?;
        c.write_all(&frame(2, &TOKEN)).await.ok()?;
        c.write_all(bytes).await.ok()?;
        loop {
            let (op, payload) = next_frame(&mut c, &mut buf).await?;
            if op == 8 {
                return Some(u16::from_be_bytes([payload[0], payload[1]]));
            }
        }
    })
}

#[test]
fn frames_that_break_the_limits_close_the_connection() {
    let dir = scratch();
    let server = start(&dir, "token:laptop\n");
    // Not masked: protocol error.
    let mut unmasked = frame(2, b"x");
    unmasked[1] &= 0x7f;
    assert_eq!(close_code_after(server.addr, &unmasked), Some(1002));
    // Text: the protocol is binary.
    assert_eq!(close_code_after(server.addr, &frame(1, b"x")), Some(1003));
    // Over the 1 MiB frame limit, refused from the header alone.
    let mut big = vec![0x82, 0x80 | 127];
    big.extend_from_slice(&((1u64 << 20) + 1).to_be_bytes());
    assert_eq!(close_code_after(server.addr, &big), Some(1009));
    server.finish(&dir);
}

#[test]
fn a_ping_is_answered_with_a_pong() {
    let dir = scratch();
    let server = start(&dir, "token:laptop\n");
    let pong = run(async {
        let (mut c, mut buf, _) = open(server.addr, UPGRADE).await?;
        c.write_all(&frame(2, &TOKEN)).await.ok()?;
        c.write_all(&frame(9, b"hi")).await.ok()?;
        // The server reads on to the Hello; the pong goes out meanwhile.
        c.write_all(&frame(2, &hello())).await.ok()?;
        loop {
            let (op, payload) = next_frame(&mut c, &mut buf).await?;
            if op == 10 {
                return Some(payload);
            }
        }
    });
    assert_eq!(pong.as_deref(), Some(&b"hi"[..]));
    server.finish(&dir);
}

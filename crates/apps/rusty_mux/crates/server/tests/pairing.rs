//! Pairing by token (C57): an unlisted tailnet peer that sends a live
//! pairing token as its first 32 bytes is admitted and stays paired.

#![cfg(target_os = "linux")]

mod common;

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

use common::{Client, PATIENCE};
use rusty_mux_proto::{Features, Message};
use rusty_mux_script::pairing::{self, State};
use rusty_mux_server::{Config, Reload, Sharing, Tailnet, serve_shared, tailnet::Whois};
use rusty_tokio::io::UnixListener;
use rusty_tokio::sync::{mpsc, oneshot};
use rusty_tokio::{Builder, LocalOptions};

const CAROL: &str = "ts:carol@example.com";
const FEATURES: Features = Features::CHECKPOINT_V6
    .union(Features::EVENT_SEQ)
    .union(Features::INSPECT);
const STATUS: &str = r#"{"BackendState":"Running","TailscaleIPs":["100.64.0.1"],"Self":{"DNSName":"box.t.ts.net."}}"#;
const WHOIS: &str =
    r#"{"Node":{"Name":"lap.t.ts.net."},"UserProfile":{"LoginName":"carol@example.com"}}"#;

fn scratch() -> PathBuf {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("rusty-mux-pair-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir(&dir).expect("scratch");
    dir
}

/// A `tailscaled` that names every peer carol; the node runs at 100.64.0.1.
fn fake_tailscaled(dir: &Path) -> PathBuf {
    let path = dir.join("tailscaled.sock");
    let listener = std::os::unix::net::UnixListener::bind(&path).expect("tailscaled");
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            std::thread::spawn(move || {
                let mut seen = Vec::new();
                let mut buf = [0u8; 1024];
                while !seen.windows(4).any(|w| w == b"\r\n\r\n") {
                    match stream.read(&mut buf) {
                        Ok(0) | Err(_) => return,
                        Ok(n) => seen.extend_from_slice(&buf[..n]),
                    }
                }
                let body = if seen.starts_with(b"GET /localapi/v0/whois") {
                    WHOIS
                } else {
                    STATUS
                };
                let reply = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nContent-Type: application/json\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(reply.as_bytes());
            });
        }
    });
    path
}

/// The pairing file with one pending token (`[n; 32]`) for carol.
fn pairing_file(dir: &Path, token: u8) -> PathBuf {
    let file = dir.join("pairing");
    let mut state = State::default();
    state
        .add("lap", &[token; 32], CAROL, now(), 3600)
        .expect("add");
    pairing::save(&file, &state.text()).expect("save");
    file
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_secs()
}

/// A running server: where its tailnet listener is, how to stop it, how to
/// send it SIGHUP's reload.
struct Started {
    addr: SocketAddr,
    stop: oneshot::Sender<()>,
    reload: mpsc::UnboundedSender<Reload>,
}

/// A shared server whose allowlist does not name carol, with pairing on.
fn start(dir: &Path, pairing: PathBuf) -> Started {
    let whois = fake_tailscaled(dir);
    let socket = dir.join("shared.sock");
    let allow = dir.join("allow");
    std::fs::write(&allow, "ts:nano@example.com\n").expect("allow");
    std::fs::set_permissions(&allow, std::os::unix::fs::PermissionsExt::from_mode(0o644))
        .expect("chmod");
    let (stop, stopped) = oneshot::channel::<()>();
    let (ready_tx, ready_rx) = std::sync::mpsc::channel::<SocketAddr>();
    let (reload, reloads) = mpsc::unbounded_channel::<Reload>();
    std::thread::spawn(move || {
        let runtime = Builder::new_current_thread()
            .build_local(&LocalOptions::default())
            .expect("runtime");
        let _ = runtime.block_on(async move {
            let listener = UnixListener::bind(&socket).expect("bind");
            let tcp = rusty_tokio::io::TcpListener::bind("127.0.0.1:0")
                .await
                .expect("tailnet");
            ready_tx
                .send(tcp.local_addr().expect("address"))
                .expect("ready");
            let tailnet = Tailnet::unchecked(tcp, Whois::new(whois)).pairing(pairing);
            serve_shared(
                listener,
                Config {
                    program: "/bin/sh".into(),
                    args: Vec::new(),
                    cwd: "/".into(),
                    console_host: rusty_mux_server::ConsoleHost::default(),
                    state_dir: None,
                    protected: Default::default(),
                    git_bases: Default::default(),
                    controls: Default::default(),
                    plugins: Default::default(),
                    grapheme_clustering: false,
                    config_file: None,
                    park_after: None,
                },
                Sharing {
                    allow,
                    tailnet: Some(tailnet),
                    tls: None,
                },
                reloads,
                async {
                    let _ = stopped.await;
                },
            )
            .await
        });
    });
    let addr = ready_rx.recv_timeout(PATIENCE).expect("bound");
    Started { addr, stop, reload }
}

/// A Unix socket whose every connection is relayed to `addr` after `first`
/// (the preface) is sent.
fn bridge(dir: &Path, addr: SocketAddr, first: Option<[u8; 32]>) -> PathBuf {
    let path = dir.join(format!("bridge{}.sock", first.map_or(0, |t| t[0])));
    let listener = std::os::unix::net::UnixListener::bind(&path).expect("bridge");
    std::thread::spawn(move || {
        for local in listener.incoming().flatten() {
            let Ok(mut remote) = TcpStream::connect(addr) else {
                continue;
            };
            if let Some(token) = first {
                let _ = remote.write_all(&token);
            }
            let (mut local_in, mut local_out) = (local.try_clone().expect("clone"), local);
            let mut remote_in = remote.try_clone().expect("clone");
            std::thread::spawn(move || {
                let mut buf = [0u8; 4096];
                while let Ok(n @ 1..) = local_in.read(&mut buf) {
                    if remote.write_all(&buf[..n]).is_err() {
                        break;
                    }
                }
                let _ = remote.shutdown(std::net::Shutdown::Both);
            });
            std::thread::spawn(move || {
                let mut buf = [0u8; 4096];
                while let Ok(n @ 1..) = remote_in.read(&mut buf) {
                    if local_out.write_all(&buf[..n]).is_err() {
                        break;
                    }
                }
                let _ = local_out.shutdown(std::net::Shutdown::Both);
            });
        }
    });
    path
}

/// Whether the server closes a connection that sends `bytes` first, without
/// a word.
fn refused(addr: SocketAddr, bytes: &[u8]) -> bool {
    let mut stream = TcpStream::connect(addr).expect("connect");
    stream.set_read_timeout(Some(PATIENCE)).expect("timeout");
    let _ = stream.write_all(bytes);
    let mut buf = [0u8; 16];
    matches!(stream.read(&mut buf), Ok(0) | Err(_))
}

#[test]
fn an_unlisted_peer_with_a_live_token_is_admitted_once_and_stays_paired() {
    let dir = scratch();
    let file = pairing_file(&dir, 7);
    let Started { addr, stop, reload } = start(&dir, file.clone());
    let door = bridge(&dir, addr, Some([7; 32]));
    let mut client = Client::connect_with(&door, FEATURES, None);
    let listed = client.answer(|req| Message::List { req });
    assert!(!listed.iter().any(|m| matches!(m, Message::Failed { .. })));

    // The file now keeps carol, and the token is spent.
    let state = State::parse(&std::fs::read_to_string(&file).expect("read")).expect("parse");
    assert_eq!(state.pending().count(), 0);
    assert_eq!(
        state.paired().map(|(id, _)| id).collect::<Vec<_>>(),
        [CAROL]
    );
    assert!(refused(addr, &[7; 32]), "the token was used twice");
    // A paired peer is listed now: no token needed.
    let plain = bridge(&dir, addr, None);
    let mut again = Client::connect_with(&plain, FEATURES, None);
    let listed = again.answer(|req| Message::List { req });
    assert!(!listed.iter().any(|m| matches!(m, Message::Failed { .. })));

    // Revoking the pairing and sending SIGHUP closes carol's connection.
    let mut state = State::parse(&std::fs::read_to_string(&file).expect("read")).expect("parse");
    state.revoke_paired(CAROL).expect("revoke");
    pairing::save(&file, &state.text()).expect("save");
    let (answer, _) = oneshot::channel();
    reload.send(answer).expect("reload");
    std::thread::sleep(Duration::from_millis(500));
    let closed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        client.answer(|req| Message::List { req })
    }));
    assert!(
        closed.is_err(),
        "carol is still served after the revocation"
    );
    let _ = stop.send(());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_unlisted_peer_without_a_live_token_is_refused() {
    let dir = scratch();
    let file = pairing_file(&dir, 7);
    let Started { addr, stop, .. } = start(&dir, file.clone());
    assert!(refused(addr, &[8; 32]), "a token nobody made");
    assert!(refused(addr, b"not a token"), "a short preface");
    std::thread::sleep(Duration::from_millis(100));
    let state = State::parse(&std::fs::read_to_string(&file).expect("read")).expect("parse");
    assert_eq!(state.pending().count(), 1, "the live token was spent");
    assert_eq!(state.paired().count(), 0);
    let _ = stop.send(());
    let _ = std::fs::remove_dir_all(&dir);
}

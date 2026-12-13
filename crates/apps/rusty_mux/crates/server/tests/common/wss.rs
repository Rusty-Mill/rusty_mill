//! A shared server with a TLS and a WebSocket listener on loopback, for the
//! C56 and C15 tests. The certificate is a throwaway one (its key is a test
//! key); the token file knows `laptop` as [`TOKEN`].

use std::net::SocketAddr;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use rusty_mux_script::token::{self, Tokens};
use rusty_mux_server::{Config, Sharing, Tls, serve_shared};
use rusty_tokio::io::{TcpListener, UnixListener};
use rusty_tokio::sync::{mpsc, oneshot};
use rusty_tokio::{Builder, LocalOptions};

use super::PATIENCE;

const CERT: &str = "MIIBlTCCATugAwIBAgIUNVCXzQ2FEC2YXUZSvYW3emOili0wCgYIKoZIzj0EAwIwFDESMBAGA1UEAwwJbG9jYWxob3N0MCAXDTI2MTExMzIxMDUwMVoYDzIxMjYxMDIwMjEwNTAxWjAUMRIwEAYDVQQDDAlsb2NhbGhvc3QwWTATBgcqhkjOPQIBBggqhkjOPQMBBwNCAASGBIhUN8Mhly8WdTpSksdLzUi0wz+clGPZsfzZyD7dFD9T7CvJQK3hp5wfwXMx41/9AwO1zAKomyfSZ3t/4nLEo2kwZzAdBgNVHQ4EFgQUdz4TCJsOC9W3ESAwqTBkw2vpuLUwHwYDVR0jBBgwFoAUdz4TCJsOC9W3ESAwqTBkw2vpuLUwDwYDVR0TAQH/BAUwAwEB/zAUBgNVHREEDTALgglsb2NhbGhvc3QwCgYIKoZIzj0EAwIDSAAwRQIhAM/uQE1htwBDUiTWpEzxPvFjWH7CUGDzIOpg3S+ILq5SAiA/2pdwmEPSIk0accKOYLRpcxeOQGWPugOzlJHK3rV74w==";
const KEY: &str = "MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQg+i39n8x4u+BcjKalH5jKPPeqGm3LgDG6fHidpE1ifRihRANCAASGBIhUN8Mhly8WdTpSksdLzUi0wz+clGPZsfzZyD7dFD9T7CvJQK3hp5wfwXMx41/9AwO1zAKomyfSZ3t/4nLE";

pub const TOKEN: [u8; token::LEN] = [7; token::LEN];

pub fn scratch() -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("rusty-mux-tls-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir(&dir).expect("scratch");
    dir
}

pub fn write(dir: &Path, name: &str, text: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, text).expect("write");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).expect("chmod");
    path
}

pub struct Server {
    pub addr: SocketAddr,
    /// The owner's Unix socket.
    pub socket: PathBuf,
    stop: oneshot::Sender<()>,
    /// Kept open: the reload channel closing ends the server's reloader.
    _reload: mpsc::UnboundedSender<rusty_mux_server::Reload>,
}

/// A shared server with a WebSocket listener whose allowlist is `allow` and whose
/// token file says the token `laptop` is [`TOKEN`].
pub fn start(dir: &Path, allow: &str) -> Server {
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
    let socket_path = socket.clone();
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
        socket: socket_path,
        addr: ready_rx.recv_timeout(PATIENCE).expect("bound"),
        stop,
        _reload: reload,
    }
}

impl Server {
    pub fn finish(self, dir: &Path) {
        let _ = self.stop.send(());
        let _ = std::fs::remove_dir_all(dir);
    }
}

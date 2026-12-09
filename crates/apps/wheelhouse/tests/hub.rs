//! The host hub's real dialer against real servers: a saved host that
//! answers lists its sessions, and one that does not is down, without the
//! other waiting for it.

#![cfg(target_os = "linux")]

use std::path::PathBuf;
use std::sync::mpsc::channel;
use std::time::Duration;

use rusty_mux_client::stop::Stop;
use rusty_mux_server::{Config, ConsoleHost, serve};
use rusty_tokio::io::UnixListener;
use rusty_tokio::{Builder, LocalOptions};
use wheelhouse::dialer::Dialer;
use wheelhouse::hub::{Dial, Fail};
use wheelhouse::source::attach;

const PATIENCE: Duration = Duration::from_secs(20);

/// Starts a server running `/bin/sh` on a fresh socket.
fn start_server() -> PathBuf {
    let state_dir: Option<PathBuf> = None;
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let path =
        std::env::temp_dir().join(format!("rusty-mux-gui-hub-{}-{n}.sock", std::process::id()));
    let config = Config {
        program: "/bin/sh".into(),
        args: Vec::new(),
        cwd: "/".into(),
        console_host: ConsoleHost::default(),
        state_dir,
        protected: Default::default(),
        git_bases: Default::default(),
        park_after: None,
        controls: Default::default(),
        grapheme_clustering: false,
        config_file: None,
        plugins: Default::default(),
    };
    let (ready_tx, ready_rx) = channel();
    let bind = path.clone();
    std::thread::spawn(move || {
        let runtime = Builder::new_current_thread()
            .build_local(&LocalOptions::default())
            .expect("runtime");
        runtime.block_on(async move {
            let listener = UnixListener::bind(&bind).expect("bind");
            ready_tx.send(()).expect("ready");
            serve(listener, config).await.expect("serve");
        });
    });
    ready_rx.recv_timeout(PATIENCE).expect("server bound");
    path
}

#[test]
fn a_saved_host_lists_its_sessions_and_a_dead_one_is_down() {
    let socket = start_server();
    // The first attach makes a session with a window and a block.
    let attached = attach(&socket, None).expect("attach");
    let dir = std::env::temp_dir().join(format!("rusty-mux-gui-hub-files-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let hosts = dir.join("hosts.json");
    let json = format!(
        r#"{{"hosts":[{{"name":"here","addresses":[{{"socket":"{}"}}]}},{{"name":"gone","addresses":[{{"socket":"{}/none.sock"}}]}}]}}"#,
        socket.display(),
        dir.display()
    );
    std::fs::write(&hosts, json).expect("hosts file");
    let dialer = Dialer {
        hosts: Some(hosts),
        config: None,
        ssh: None,
        home: None,
    };
    assert_eq!(dialer.names(), ["here", "gone"]);
    let stop = || Stop::after(PATIENCE);
    let listed = dialer.list("here", &stop()).expect("here answers");
    assert_eq!(listed.len(), 1, "{listed:?}");
    assert_eq!((listed[0].windows, listed[0].can_show), (1, true));
    assert_eq!(dialer.list("gone", &stop()), Err(Fail::Down));
    assert_eq!(dialer.list("nobody", &stop()), Err(Fail::Down));
    drop(attached);
    let _ = std::fs::remove_dir_all(&dir);
}

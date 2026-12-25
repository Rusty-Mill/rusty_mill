#![allow(clippy::unwrap_used)]
//! The Streamable HTTP transport against the first-party HTTP client, in both
//! handshake modes: the same scenario as the stdio interop test, over real
//! sockets.

mod common;
#[path = "common/fixture.rs"]
mod fixture;

use common::{classic_subscribe, config, exercise, Mode, Recorder};
use rusty_mcp_client_native::{Client, HttpConfig as ClientHttp, HttpTransport};
use rusty_mcp_server::{bind_http, HttpConfig};
use rusty_serve::Limits;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// The same server as `examples/interop_server.rs`, over HTTP.
fn serve(saw_cancel: Arc<AtomicBool>) -> (String, rusty_serve::ShutdownHandle) {
    let server = fixture::interop_server(move || saw_cancel.store(true, Ordering::SeqCst));
    let config = HttpConfig {
        keep_alive: Duration::from_millis(50),
        ..HttpConfig::default()
    };
    let http = bind_http(
        Arc::new(server),
        "127.0.0.1:0".parse().unwrap(),
        config,
        Limits::default(),
    )
    .unwrap();
    let url = format!("http://{}/mcp", http.local_addr().unwrap());
    let stop = http.shutdown_handle().unwrap();
    std::thread::spawn(move || http.run().unwrap());
    (url, stop)
}

fn run(mode: Mode) {
    let saw_cancel = Arc::new(AtomicBool::new(false));
    let (url, stop) = serve(saw_cancel.clone());
    let transport = HttpTransport::new(ClientHttp::new(url)).unwrap();
    let recorder = Recorder::default();
    let mut client = Client::connect(
        transport,
        config(mode),
        recorder.clone(),
        Duration::from_secs(10),
    )
    .unwrap();
    if matches!(mode, Mode::Classic) {
        classic_subscribe(&mut client, &recorder);
    }
    let observed = move || saw_cancel.load(Ordering::SeqCst);
    exercise(mode, client, &recorder, &observed);
    stop.shutdown();
}

#[test]
fn the_first_party_http_client_works_with_the_initialize_handshake() {
    run(Mode::Classic);
}

#[test]
fn the_first_party_http_client_works_with_server_discover() {
    run(Mode::Stateless);
}

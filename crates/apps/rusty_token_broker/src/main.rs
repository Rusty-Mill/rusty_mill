//! `rusty_token_broker <config.toml>`: serve until SIGTERM, then drain.

use rusty_token_broker::{build_broker, config, server, signal};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

/// How long SIGTERM waits for in-flight requests.
const DRAIN: Duration = Duration::from_secs(30);

fn main() -> ExitCode {
    let Some(path) = std::env::args_os().nth(1).map(PathBuf::from) else {
        eprintln!("usage: rusty_token_broker <config.toml>");
        return ExitCode::from(2);
    };
    match run(&path) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("rusty_token_broker: {message}");
            ExitCode::FAILURE
        }
    }
}

fn run(path: &std::path::Path) -> Result<(), String> {
    let loaded = config::load(path).map_err(|e| e.to_string())?;
    let addr = loaded.config.listen;
    let loaded_tls = loaded.tls.clone();
    let broker = build_broker(loaded)?;
    let scheme = if loaded_tls.is_some() {
        "https"
    } else {
        "http"
    };
    let server = match loaded_tls {
        Some(acceptor) => server::bind_tls(broker, addr, acceptor),
        None => server::bind(broker, addr),
    }
    .map_err(|e| format!("cannot listen on {addr}: {e}"))?;
    let bound = server.local_addr().map_err(|e| e.to_string())?;
    let handle = server.shutdown_handle().map_err(|e| e.to_string())?;
    signal::install();
    let watcher = handle.clone();
    std::thread::spawn(move || {
        while !signal::stop_requested() {
            std::thread::sleep(Duration::from_millis(100));
        }
        watcher.shutdown();
    });
    println!("rusty_token_broker listening on {scheme}://{bound}");
    server.run().map_err(|e| e.to_string())?;
    if !handle.wait_idle(DRAIN) {
        return Err("in-flight requests did not finish before the drain deadline".to_string());
    }
    println!("rusty_token_broker stopped");
    Ok(())
}

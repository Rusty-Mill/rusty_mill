//! A hub for tests, owned by the test: it runs on a thread of its own, and
//! dropping it stops the hub and joins that thread. `nexus_memory_hub::serve`
//! bounds the stop, so a test never waits on a hub for long.
//!
//! Shared by this crate's tests and `nexus-memory`'s (`#[path]`), which reach
//! the hub only through its public `serve`.

use std::fmt;
use std::ops::Deref;
use std::thread::JoinHandle;

use nexus_memory_hub::AppState;

/// A running hub; derefs to its base URL.
pub struct Hub {
    url: String,
    stop: Option<tokio::sync::oneshot::Sender<()>>,
    thread: Option<JoinHandle<std::io::Result<()>>>,
}

/// Serves `state` on a loopback port chosen by the OS.
pub fn start(state: AppState) -> Hub {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind a loopback port");
    let url = format!("http://{}", listener.local_addr().expect("local address"));
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let thread = std::thread::spawn(move || {
        nexus_memory_hub::serve(listener, state, async {
            // A dropped sender stops the hub as a sent value does.
            let _ = stopped.await;
        })
    });
    Hub {
        url,
        stop: Some(stop),
        thread: Some(thread),
    }
}

impl Deref for Hub {
    type Target = str;

    fn deref(&self) -> &str {
        &self.url
    }
}

impl fmt::Display for Hub {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.url)
    }
}

impl Drop for Hub {
    fn drop(&mut self) {
        drop(self.stop.take());
        let Some(thread) = self.thread.take() else {
            return;
        };
        let joined = thread.join();
        // Already unwinding: a second panic would abort and hide the first.
        if std::thread::panicking() {
            return;
        }
        joined
            .expect("hub thread panicked")
            .expect("hub failed to serve");
    }
}

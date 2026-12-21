//! Runs a transport on a `rusty_tokio` runtime of its own, for callers on `tokio`.
//!
//! Both HTTP transports run there: the JSON-RPC and REST bindings on `rusty_axum`, and gRPC on
//! `rusty_tonic` over `rusty_hyper`. The serve futures can be awaited from any executor; they
//! only park, and the server runs on the runtime started here.

use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

/// How long a stopped server may wait for the requests in flight, and then its runtime for its
/// tasks.
const STOP_GRACE: Duration = Duration::from_secs(5);

/// A server's graceful shutdown, not yet started.
type Shutdown = Pin<Box<dyn Future<Output = ()> + Send>>;

/// Keeps a server and its runtime running; dropping it stops them.
struct Serving {
    runtime: Option<rusty_tokio::Runtime>,
    shutdown: Option<Shutdown>,
}

impl Drop for Serving {
    fn drop(&mut self) {
        let (Some(runtime), Some(shutdown)) = (self.runtime.take(), self.shutdown.take()) else {
            return;
        };
        // The server stops accepting and closes its listener only while its runtime is still
        // running, and a graceful stop waits for the requests in flight. This is dropped on an
        // application thread that must not block, so the wait happens on a thread of its own,
        // bounded so that a stalled request cannot keep it for ever. If that thread cannot be
        // started, the closure and the runtime are dropped here, which stops them (blocking).
        let _ = std::thread::Builder::new()
            .name("rusty_a2a-stop".into())
            .spawn(move || {
                runtime.block_on(async {
                    let _ = rusty_tokio::time::timeout(STOP_GRACE, shutdown).await;
                });
                runtime.shutdown_timeout(STOP_GRACE);
            });
    }
}

/// Starts a server on `listener`, on a runtime of its own, and keeps it running until the
/// returned future is dropped.
///
/// `start` runs inside that runtime, takes the listener and returns the server's shutdown, not
/// yet awaited. Fails if the listener cannot be taken over or the server cannot start; otherwise
/// it does not return. Dropping it stops the server and then the runtime, on a thread of its
/// own (this is awaited from `tokio`, where blocking to wait for the requests in flight would
/// stall the application).
pub(crate) async fn serve_until_dropped<F, S>(
    listener: std::net::TcpListener,
    start: F,
) -> std::io::Result<()>
where
    F: FnOnce(rusty_tokio::io::TcpListener) -> std::io::Result<S>,
    S: Future<Output = ()> + Send + 'static,
{
    let runtime = rusty_tokio::Runtime::new()?;
    let started = {
        let _enter = runtime.enter();
        rusty_tokio::io::TcpListener::from_std(listener).and_then(start)
    };
    let shutdown = match started {
        Ok(shutdown) => shutdown,
        Err(e) => {
            runtime.shutdown_background();
            return Err(e);
        }
    };
    let _serving = Serving {
        runtime: Some(runtime),
        shutdown: Some(Box::pin(shutdown)),
    };
    std::future::pending::<()>().await;
    Ok(())
}

//! SIGTERM / SIGINT as a flag the main loop polls, so the process can stop
//! accepting and drain in-flight requests. The one `unsafe` in the crate.

use std::sync::atomic::{AtomicBool, Ordering};

static STOP: AtomicBool = AtomicBool::new(false);

/// Whether a termination signal has arrived.
pub fn stop_requested() -> bool {
    STOP.load(Ordering::SeqCst)
}

#[cfg(unix)]
extern "C" fn on_signal(_signal: libc::c_int) {
    // Only an atomic store: async-signal-safe.
    STOP.store(true, Ordering::SeqCst);
}

/// Route SIGTERM and SIGINT to the flag. A no-op off Unix.
#[cfg(unix)]
#[allow(unsafe_code)]
pub fn install() {
    let handler = on_signal as extern "C" fn(libc::c_int) as libc::sighandler_t;
    for sig in [libc::SIGTERM, libc::SIGINT] {
        // SAFETY: `signal` is called with a valid signal number and a
        // handler that only performs an atomic store, which is
        // async-signal-safe.
        unsafe {
            libc::signal(sig, handler);
        }
    }
}

/// Route SIGTERM and SIGINT to the flag. A no-op off Unix.
#[cfg(not(unix))]
pub fn install() {}

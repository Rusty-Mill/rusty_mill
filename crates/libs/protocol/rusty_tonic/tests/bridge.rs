//! `bridge::spawn`: work for the transport's runtime, awaited from a foreign caller. The caller
//! and the work meet only through the returned future, and dropping it cancels the work.
//!
//! The foreign caller is a std-only executor ([`block_on`]): a plain `Future` polled by a thread
//! that parks, with no runtime context of any kind.
#![allow(clippy::unwrap_used)]

use std::future::Future;
use std::pin::pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};
use std::thread::{self, Thread};
use std::time::{Duration, Instant};

use rusty_tonic::bridge::spawn;
use rusty_tonic::Code;

struct Unpark(Thread);

impl Wake for Unpark {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
}

/// Polls `f` on this thread until it is ready, or until `limit` passes (then `None`).
fn block_on_for<F: Future>(f: F, limit: Duration) -> Option<F::Output> {
    let waker = Waker::from(Arc::new(Unpark(thread::current())));
    let mut cx = Context::from_waker(&waker);
    let mut f = pin!(f);
    let deadline = Instant::now() + limit;
    loop {
        if let Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return Some(v);
        }
        let left = deadline.checked_duration_since(Instant::now())?;
        thread::park_timeout(left);
    }
}

/// Polls `f` to completion on this thread, failing rather than hanging.
fn block_on<F: Future>(f: F) -> F::Output {
    block_on_for(f, Duration::from_secs(30)).expect("timed out")
}

/// Sets a flag when dropped.
struct Dropped(Arc<AtomicBool>);

impl Drop for Dropped {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

/// Waits (up to five seconds) for `flag`, and fails rather than hang if it never comes.
fn flag_is_set(flag: &AtomicBool) -> bool {
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(5) {
        if flag.load(Ordering::SeqCst) {
            return true;
        }
        thread::sleep(Duration::from_millis(10));
    }
    false
}

#[test]
fn the_result_comes_back_to_a_foreign_caller() {
    let out = block_on(spawn(async { 7 }).unwrap()).unwrap();
    assert_eq!(out, 7);
}

#[test]
fn the_work_runs_on_the_transports_runtime_not_the_callers() {
    assert!(
        rusty_tokio::runtime::Handle::try_current().is_none(),
        "the caller has no rusty_tokio runtime"
    );
    let caller = thread::current().id();
    let (on_runtime, same_thread) = block_on(
        spawn(async move {
            (
                rusty_tokio::runtime::Handle::try_current().is_some(),
                thread::current().id() == caller,
            )
        })
        .unwrap(),
    )
    .unwrap();
    assert!(on_runtime, "the work runs inside the transport's runtime");
    assert!(!same_thread, "the work must not run on the caller's thread");
    let slept = block_on(
        spawn(async { rusty_tokio::time::sleep(Duration::from_millis(5)).await }).unwrap(),
    );
    assert!(slept.is_ok(), "the work has rusty_tokio's timers");
}

#[test]
fn many_calls_at_once_all_finish() {
    let calls: Vec<_> = (0..200u32)
        .map(|n| spawn(async move { n * 2 }).unwrap())
        .collect();
    let mut total = 0;
    for call in calls {
        total += block_on(call).unwrap();
    }
    assert_eq!(total, (0..200u32).map(|n| n * 2).sum::<u32>());
}

#[test]
fn dropping_the_wait_cancels_the_work() {
    let dropped = Arc::new(AtomicBool::new(false));
    let guard = Dropped(dropped.clone());
    let started = Arc::new(AtomicBool::new(false));
    let seen = started.clone();
    let call = spawn(async move {
        let _guard = guard;
        seen.store(true, Ordering::SeqCst);
        rusty_tokio::time::sleep(Duration::from_secs(60)).await;
    })
    .unwrap();
    // The work has begun, then the caller gives up.
    assert!(block_on_for(call, Duration::from_millis(100)).is_none());
    assert!(started.load(Ordering::SeqCst));
    assert!(flag_is_set(&dropped), "the work kept running");
}

#[test]
fn a_panic_in_the_work_is_an_internal_error() {
    let out = block_on(
        spawn(async {
            if true {
                panic!("boom");
            }
        })
        .unwrap(),
    );
    assert_eq!(out.unwrap_err().code(), Code::Internal);
}

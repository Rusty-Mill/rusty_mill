//! Push-style watching: a background thread runs a poll and sends what it finds,
//! so a consumer waits on a channel instead of driving a loop (Mill Board #1794).

use crate::Error;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::Duration;

/// A running watch. Dropping it stops and joins the thread, which waits for at
/// most the poll in progress. Unread items are buffered without bound, so drain
/// it or drop it.
#[derive(Debug)]
pub struct Subscription<T> {
    changes: Receiver<Result<T, Error>>,
    stop: Option<Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl<T> Subscription<T> {
    /// Changes as they are found, and poll failures. A disconnected channel
    /// means the thread is gone (the poll panicked) and nothing more arrives.
    pub fn changes(&self) -> &Receiver<Result<T, Error>> {
        &self.changes
    }
}

impl<T> Drop for Subscription<T> {
    fn drop(&mut self) {
        // Disconnecting `stop` wakes the thread out of its wait at once.
        drop(self.stop.take());
        if let Some(thread) = self.thread.take() {
            // A panic in the poll was already reported: it disconnected `changes`.
            let _ = thread.join();
        }
    }
}

/// Calls `poll` now, discarding what it returns (the baseline), then every
/// `every` on a new thread, sending each item it returns. A [`crate::Differ`]
/// over a second handle on a store sees what any other writer commits:
///
/// ```
/// use rusty_vmd::{spawn_watch, Differ, MemStore};
/// use std::time::Duration;
///
/// let (store, mut differ) = (MemStore::new(), Differ::new());
/// let watch = spawn_watch(Duration::from_secs(1), move || differ.poll(&store))?;
/// assert!(watch.changes().try_recv().is_err());
/// # Ok::<(), rusty_vmd::Error>(())
/// ```
///
/// This polls for the consumer; it is not an event log. Several writes between
/// two polls arrive as one change. A failing poll sends its error once, and
/// again only if the error changes or recurs after a success.
///
/// # Errors
/// The baseline poll's error; [`Error::Unsupported`] if `every` is zero;
/// [`Error::Io`] if no thread can be started.
pub fn spawn_watch<T: Send + 'static>(
    every: Duration,
    mut poll: impl FnMut() -> Result<Vec<T>, Error> + Send + 'static,
) -> Result<Subscription<T>, Error> {
    if every.is_zero() {
        return Err(Error::Unsupported("watch: the interval must not be zero"));
    }
    poll()?;
    let (send, changes) = mpsc::channel();
    let (stop, stopped) = mpsc::channel::<()>();
    let run = move || {
        let mut failing = None;
        while stopped.recv_timeout(every) == Err(RecvTimeoutError::Timeout) {
            let items = match poll() {
                Ok(items) => {
                    failing = None;
                    items.into_iter().map(Ok).collect()
                }
                Err(e) if failing.as_ref() == Some(&e) => Vec::new(),
                Err(e) => {
                    failing = Some(e.clone());
                    vec![Err(e)]
                }
            };
            if items.into_iter().any(|item| send.send(item).is_err()) {
                return;
            }
        }
    };
    let thread = thread::Builder::new()
        .name("vmd-watch".into())
        .spawn(run)
        .map_err(|e| Error::Io(format!("watch: cannot start a thread: {e}")))?;
    Ok(Subscription {
        changes,
        stop: Some(stop),
        thread: Some(thread),
    })
}

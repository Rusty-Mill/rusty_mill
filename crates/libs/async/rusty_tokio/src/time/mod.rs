//! Timers: a single background thread holding a min-heap of deadlines,
//! sleeping until the nearest one (or until told a nearer one just
//! arrived), and waking whichever tasks are due.
//!
//! Every deadline is compared against a `Clock` rather than raw
//! `Instant::now()` directly, so [`pause`]/[`advance`] can swap in a
//! manually-driven virtual clock for deterministic tests -- see that
//! module's docs, and [`pause`]'s, for the full picture.
//!
//! Every public deadline is a [`time::Instant`](Instant) (tokio's type,
//! read from that same clock), not `std::time::Instant` -- see
//! `instant.rs`'s docs for why. Internally the driver still keys its
//! heap on the wrapped `std::time::Instant`; conversion happens only at
//! the public boundary.

mod clock;
mod instant;

pub use instant::Instant;

use crate::runtime::Handle;
use clock::Clock;
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::task::{Context, Poll, Waker};
use std::time::Duration;
// The driver's own representation; the public type is `Instant` above.
use std::time::Instant as StdInstant;

struct Inner {
    heap: BinaryHeap<Reverse<(StdInstant, u64)>>,
    wakers: HashMap<u64, Waker>,
}

pub(crate) struct TimerDriver {
    inner: Mutex<Inner>,
    condvar: Condvar,
    next_id: AtomicU64,
    shutdown: AtomicBool,
    thread: Mutex<Option<std::thread::JoinHandle<()>>>,
    clock: Clock,
}

impl TimerDriver {
    pub(crate) fn new() -> Self {
        TimerDriver {
            inner: Mutex::new(Inner {
                heap: BinaryHeap::new(),
                wakers: HashMap::new(),
            }),
            condvar: Condvar::new(),
            next_id: AtomicU64::new(0),
            shutdown: AtomicBool::new(false),
            thread: Mutex::new(None),
            clock: Clock::new(),
        }
    }

    /// What this driver currently considers "now" -- real wall-clock
    /// time, unless [`pause`] has switched it to a paused virtual clock.
    pub(crate) fn now(&self) -> StdInstant {
        self.clock.now()
    }

    pub(crate) fn is_paused(&self) -> bool {
        self.clock.is_paused()
    }

    /// # Panics
    /// Panics if already paused.
    pub(crate) fn pause(&self) {
        let changed = self.change_clock(Clock::pause);
        assert!(changed, "time is already paused");
    }

    /// # Panics
    /// Panics if not currently paused.
    pub(crate) fn resume(&self) {
        let changed = self.change_clock(Clock::resume);
        assert!(changed, "time is not paused");
    }

    /// Applies a pause-state change under `inner` and wakes the timer
    /// thread. The thread reads the pause state under `inner` and then
    /// waits, so a change published without it can land in between and
    /// go unseen until the 200 ms poll (#587).
    fn change_clock(&self, change: fn(&Clock) -> bool) -> bool {
        let inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        let changed = change(&self.clock);
        drop(inner);
        if changed {
            self.condvar.notify_all();
        }
        changed
    }

    /// See [`advance`]'s docs -- this is its actual
    /// implementation. Advances the paused virtual clock towards
    /// `duration` from now, one due deadline at a time (re-checking the
    /// heap fresh on every iteration, not a pre-snapshotted list) so
    /// that a task woken by one firing -- e.g. one that immediately
    /// registers another, shorter sleep -- has its new deadline picked
    /// up too, as long as it still falls within the advanced span.
    /// `yield_now().await` between each firing gives the scheduler a
    /// chance to actually run whatever got woken before the next
    /// deadline (if any) is processed, rather than firing everything
    /// and only letting any of it run once `advance` itself returns.
    ///
    /// A `resume()` that lands during one of those yields ends the
    /// advance early: time is real again, so there is nothing to move.
    pub(crate) async fn advance(self: &Arc<Self>, duration: Duration) {
        assert!(
            self.is_paused(),
            "time::advance() requires time::pause() first"
        );
        let target = self.clock.now() + duration;
        loop {
            let next_due = {
                let guard = self.inner.lock().unwrap();
                guard.heap.peek().map(|&Reverse((deadline, _))| deadline)
            };
            match next_due {
                Some(deadline) if deadline <= target => {
                    if !self.clock.set(deadline) {
                        return;
                    }
                    let guard = self.inner.lock().unwrap();
                    self.fire_due(guard, deadline);
                    crate::task::yield_now().await;
                }
                _ => break,
            }
        }
        self.clock.set(target);
    }

    /// Auto-advance, tokio's paused-clock behavior: called by the
    /// current-thread scheduler when it is about to park with nothing
    /// runnable, so a paused runtime that is only waiting on timers jumps
    /// straight to the next one instead of waiting forever (nothing else
    /// would ever move a paused clock). Moves the clock to the earliest
    /// deadline something still waits on, fires it, and returns whether
    /// it did; `false` when not paused or no timer is pending.
    ///
    /// Cancelled entries (their `Sleep` was dropped -- e.g. a `timeout`
    /// whose future won) are popped first rather than advanced to: they
    /// stay in the heap until reached (see `cancel`), and jumping the
    /// clock to a deadline nobody waits on would make virtual time leap
    /// for no observable reason.
    pub(crate) fn auto_advance(&self) -> bool {
        if !self.clock.is_paused() {
            return false;
        }
        let mut guard = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        let deadline = loop {
            let Some(&Reverse((deadline, id))) = guard.heap.peek() else {
                return false;
            };
            if guard.wakers.contains_key(&id) {
                break deadline;
            }
            guard.heap.pop();
        };
        let Some(now) = self.clock.advance_to(deadline) else {
            return false;
        };
        self.fire_due(guard, now);
        true
    }

    pub(crate) fn start(self: &Arc<Self>) {
        let driver = self.clone();
        let handle = std::thread::Builder::new()
            .name("rusty_tokio-timer".to_string())
            .spawn(move || driver.event_loop())
            .expect("failed to spawn rusty_tokio timer thread");
        *self.thread.lock().unwrap() = Some(handle);
    }

    fn event_loop(&self) {
        loop {
            let guard = self.inner.lock().unwrap();
            // Checked with `inner` held, which `shutdown` takes to set the
            // flag: either the flag is seen here, or this thread is already
            // waiting when `shutdown`'s notify comes.
            if self.shutdown.load(Ordering::Acquire) {
                return;
            }
            let now = self.clock.now();
            match guard.heap.peek().copied() {
                None => {
                    // Nothing scheduled: wait to be told otherwise. The
                    // bounded wait is a safety net so `shutdown` is
                    // re-checked periodically even without a notify.
                    let _ = self
                        .condvar
                        .wait_timeout(guard, Duration::from_millis(200))
                        .unwrap();
                }
                Some(Reverse((deadline, _))) if deadline <= now => {
                    self.fire_due(guard, now);
                }
                Some(_) if self.clock.is_paused() => {
                    // Virtual time only moves when `advance()` says so --
                    // there's no real-time deadline to compute a sleep
                    // duration from, so just wait to be re-notified
                    // (`pause`/`resume` notify; `advance` fires timers
                    // itself), bounded the same way the "nothing
                    // scheduled" branch is.
                    let _ = self
                        .condvar
                        .wait_timeout(guard, Duration::from_millis(200))
                        .unwrap();
                }
                Some(Reverse((deadline, _))) => {
                    let _ = self.condvar.wait_timeout(guard, deadline - now).unwrap();
                }
            }
        }
    }

    fn fire_due(&self, mut guard: std::sync::MutexGuard<'_, Inner>, now: StdInstant) {
        let mut due = Vec::new();
        while let Some(&Reverse((deadline, id))) = guard.heap.peek() {
            if deadline > now {
                break;
            }
            guard.heap.pop();
            if let Some(waker) = guard.wakers.remove(&id) {
                due.push(waker);
            }
        }
        drop(guard);
        for waker in due {
            waker.wake();
        }
    }

    fn register(&self, deadline: StdInstant, waker: Waker) -> u64 {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        // Waker clone and drop run user code that may call back into this
        // driver, so neither happens while `inner` is held (#588).
        let stored = waker.clone();
        let mut guard = self.inner.lock().unwrap();
        guard.heap.push(Reverse((deadline, id)));
        guard.wakers.insert(id, stored);
        drop(guard);
        // A newly registered deadline might be sooner than whatever the
        // timer thread is currently sleeping until.
        self.condvar.notify_one();
        // `shutdown()` joins the background event-loop thread -- once
        // that's happened, nothing is ever going to pop this entry back
        // off the heap and fire it, so this registration would
        // otherwise sit here forever with no way to ever wake its task.
        // Waking immediately instead lets the caller's next poll of
        // `Sleep`/`Interval` re-check its own deadline against
        // `self.timer.now()` directly (already-due deadlines resolve
        // right away; a still-future one re-registers and hits this
        // same immediate-wake path again, a bounded busy-poll rather
        // than a silent hang -- acceptable for the brief window a task
        // might still be getting polled during runtime shutdown).
        if self.shutdown.load(Ordering::Acquire) {
            waker.wake();
        }
        id
    }

    fn update_waker(&self, id: u64, waker: Waker) {
        // Clone before locking and drop the old waker after unlocking;
        // see `register`.
        let stored = waker.clone();
        let mut guard = self.inner.lock().unwrap();
        let old = guard.wakers.insert(id, stored);
        drop(guard);
        drop(old);
        // See `register`'s identical check for why.
        if self.shutdown.load(Ordering::Acquire) {
            waker.wake();
        }
    }

    fn cancel(&self, id: u64) {
        // The heap entry itself is left in place -- removing from a
        // binary heap isn't O(1) -- and simply skipped when it's popped
        // since its waker is gone by then. The removed waker is dropped
        // after unlocking; see `register`.
        let mut guard = self.inner.lock().unwrap();
        let removed = guard.wakers.remove(&id);
        drop(guard);
        drop(removed);
    }

    pub(crate) fn shutdown(&self) {
        // Set under `inner` so it cannot land between the timer thread's
        // check and its wait (see `event_loop`).
        {
            let _inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
            self.shutdown.store(true, Ordering::Release);
        }
        self.condvar.notify_all();
        if let Some(handle) = self.thread.lock().unwrap().take() {
            let _ = handle.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;
    use std::task::Wake;

    struct FlagWaker(AtomicBool);

    impl Wake for FlagWaker {
        fn wake(self: Arc<Self>) {
            self.0.store(true, Ordering::SeqCst);
        }
        fn wake_by_ref(self: &Arc<Self>) {
            self.0.store(true, Ordering::SeqCst);
        }
    }

    #[test]
    fn register_after_shutdown_wakes_immediately_instead_of_hanging_forever() {
        let driver = Arc::new(TimerDriver::new());
        driver.start();
        driver.shutdown();

        let flag = Arc::new(FlagWaker(AtomicBool::new(false)));
        let waker = Waker::from(flag.clone());
        let deadline = driver.now() + Duration::from_secs(3600);
        driver.register(deadline, waker);

        assert!(
            flag.0.load(Ordering::SeqCst),
            "a registration made after the background thread already exited must wake \
             immediately -- nothing is ever coming back to fire it otherwise"
        );
    }

    /// A shutdown that lands after the timer thread checked the flag but
    /// before it started waiting still ends the wait (#582). The test
    /// holds `inner` so the thread stops between the two, then shuts down.
    #[test]
    fn shutdown_between_the_flag_check_and_the_wait_is_not_lost() {
        let driver = Arc::new(TimerDriver::new());
        let deadline = driver.now() + Duration::from_secs(3600);
        driver.register(deadline, Waker::noop().clone());
        let held = driver.inner.lock().unwrap();
        driver.start();
        // Let the thread pass its flag check and block on `inner`. Too
        // short a pause can only make the test pass vacuously, never fail.
        std::thread::sleep(Duration::from_millis(100));
        let (done, finished) = std::sync::mpsc::channel();
        let stopper = driver.clone();
        std::thread::spawn(move || {
            stopper.shutdown();
            let _ = done.send(());
        });
        // Give `shutdown` time to publish and notify while nobody waits.
        std::thread::sleep(Duration::from_millis(100));
        drop(held);
        finished
            .recv_timeout(Duration::from_secs(10))
            .expect("shutdown returns instead of waiting out the hour-long timer");
    }

    /// Runs `change` on another thread while the test holds `inner`, and
    /// reports whether the pause state moved before the guard dropped.
    fn pause_state_changes_without_inner(
        driver: &Arc<TimerDriver>,
        change: fn(&TimerDriver),
    ) -> bool {
        let before = driver.is_paused();
        let held = driver.inner.lock().unwrap();
        let changer = driver.clone();
        let thread = std::thread::spawn(move || change(&changer));
        // Too short a pause can only make the test pass vacuously.
        std::thread::sleep(Duration::from_millis(100));
        let moved = driver.is_paused() != before;
        drop(held);
        thread.join().expect("pause or resume panicked");
        assert_ne!(
            driver.is_paused(),
            before,
            "the change lands once inner is free"
        );
        moved
    }

    /// The timer thread reads the pause state under `inner` and then
    /// waits, so `pause` and `resume` publish under `inner` too, or a
    /// change that lands in between is lost for up to 200 ms (#587).
    #[test]
    fn pause_changes_the_clock_under_inner() {
        let driver = Arc::new(TimerDriver::new());
        assert!(
            !pause_state_changes_without_inner(&driver, TimerDriver::pause),
            "pause changed the clock without holding inner"
        );
    }

    #[test]
    fn resume_changes_the_clock_under_inner() {
        let driver = Arc::new(TimerDriver::new());
        driver.pause();
        assert!(
            !pause_state_changes_without_inner(&driver, TimerDriver::resume),
            "resume changed the clock without holding inner"
        );
    }

    /// A misuse panic from `pause` or `resume` must not poison the
    /// driver's locks, or every later timer call panics too.
    #[test]
    fn a_double_pause_or_resume_panics_without_breaking_the_driver() {
        let driver = TimerDriver::new();
        let quiet = std::panic::AssertUnwindSafe(&driver);
        assert!(std::panic::catch_unwind(|| quiet.resume()).is_err());
        driver.pause();
        assert!(std::panic::catch_unwind(|| quiet.pause()).is_err());
        assert!(driver.is_paused());
        let _ = driver.now();
        driver.resume();
        driver.register(
            driver.now() + Duration::from_secs(3600),
            Waker::noop().clone(),
        );
    }

    /// A waker that calls back into the timer driver when it is cloned
    /// (if `on_clone`) and when it is dropped, the way a user waker may.
    struct Reentrant {
        driver: Arc<TimerDriver>,
        on_clone: bool,
    }

    impl Reentrant {
        fn poke(&self) {
            // Takes `inner`; deadlocks if the caller already holds it.
            self.driver.cancel(u64::MAX);
        }

        fn waker(driver: &Arc<TimerDriver>, on_clone: bool) -> Waker {
            use std::task::{RawWaker, RawWakerVTable};
            unsafe fn clone(data: *const ()) -> RawWaker {
                // SAFETY: every data pointer comes from Arc::into_raw below.
                let value = unsafe { &*data.cast::<Reentrant>() };
                if value.on_clone {
                    value.poke();
                }
                // SAFETY: the borrowed waker keeps this allocation alive.
                unsafe { Arc::increment_strong_count(data.cast::<Reentrant>()) };
                RawWaker::new(data, &VTABLE)
            }
            unsafe fn drop_raw(data: *const ()) {
                // SAFETY: each raw waker owns exactly one Arc reference.
                let value = unsafe { Arc::from_raw(data.cast::<Reentrant>()) };
                value.poke();
            }
            unsafe fn wake(data: *const ()) {
                // SAFETY: wake consumes the same reference as drop.
                unsafe { drop_raw(data) };
            }
            unsafe fn wake_by_ref(_: *const ()) {}
            static VTABLE: RawWakerVTable = RawWakerVTable::new(clone, wake, wake_by_ref, drop_raw);
            let value = Arc::new(Reentrant {
                driver: driver.clone(),
                on_clone,
            });
            let raw = RawWaker::new(Arc::into_raw(value).cast(), &VTABLE);
            // SAFETY: the vtable keeps Arc ownership for every operation.
            unsafe { Waker::from_raw(raw) }
        }
    }

    /// Runs `op` on its own thread and fails if it does not finish:
    /// re-entering `inner` from a waker deadlocks instead of returning.
    fn finishes(what: &str, op: impl FnOnce() + Send + 'static) {
        let (done, finished) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            op();
            let _ = done.send(());
        });
        finished
            .recv_timeout(Duration::from_secs(10))
            .unwrap_or_else(|_| panic!("{what} deadlocked on a re-entrant waker"));
    }

    /// Waker clone and drop run user code, which may call back into the
    /// driver, so neither happens while `inner` is held (#588).
    #[test]
    fn wakers_are_cloned_and_dropped_outside_inner() {
        let driver = Arc::new(TimerDriver::new());
        let later = driver.now() + Duration::from_secs(3600);

        let d = driver.clone();
        finishes("register cloning the waker", move || {
            d.register(later, Reentrant::waker(&d, true));
        });
        let id = driver.register(later, Waker::noop().clone());
        let d = driver.clone();
        finishes("update_waker cloning the waker", move || {
            d.update_waker(id, Reentrant::waker(&d, true));
        });

        let id = driver.register(later, Reentrant::waker(&driver, false));
        let d = driver.clone();
        finishes("update_waker dropping the old waker", move || {
            d.update_waker(id, Waker::noop().clone());
        });
        let id = driver.register(later, Reentrant::waker(&driver, false));
        let d = driver.clone();
        finishes("cancel dropping the waker", move || d.cancel(id));
    }

    /// Resumes paused time when its last reference goes, as a user
    /// waker's destructor may.
    struct ResumeOnDrop(Arc<TimerDriver>);

    // Waking is irrelevant here; only the destructor matters, which
    // `Waker::noop()` cannot carry.
    #[allow(clippy::manual_noop_waker)]
    impl Wake for ResumeOnDrop {
        fn wake(self: Arc<Self>) {}
    }

    impl Drop for ResumeOnDrop {
        fn drop(&mut self) {
            self.0.resume();
        }
    }

    /// `pause` and `resume` take `inner` (#587), so a stored waker whose
    /// destructor resumes time must not be dropped under it (#588):
    /// cancelling a paused `Sleep`, or replacing its waker, finishes.
    #[test]
    fn a_waker_destructor_can_resume_paused_time() {
        let driver = Arc::new(TimerDriver::new());
        let later = driver.now() + Duration::from_secs(3600);
        let resumer = |d: &Arc<TimerDriver>| Waker::from(Arc::new(ResumeOnDrop(d.clone())));

        driver.pause();
        let id = driver.register(later, resumer(&driver));
        let d = driver.clone();
        finishes("cancel dropping a resuming waker", move || d.cancel(id));
        assert!(!driver.is_paused(), "the destructor resumed time");

        driver.pause();
        let id = driver.register(later, resumer(&driver));
        let d = driver.clone();
        finishes("update_waker dropping a resuming waker", move || {
            d.update_waker(id, Waker::noop().clone());
        });
        assert!(!driver.is_paused(), "the destructor resumed time");
    }

    #[test]
    fn update_waker_after_shutdown_wakes_immediately_instead_of_hanging_forever() {
        let driver = Arc::new(TimerDriver::new());
        driver.start();

        let first_flag = Arc::new(FlagWaker(AtomicBool::new(false)));
        let deadline = driver.now() + Duration::from_secs(3600);
        let id = driver.register(deadline, Waker::from(first_flag));

        driver.shutdown();

        let second_flag = Arc::new(FlagWaker(AtomicBool::new(false)));
        driver.update_waker(id, Waker::from(second_flag.clone()));

        assert!(
            second_flag.0.load(Ordering::SeqCst),
            "re-polling an already-registered Sleep after the driver shut down must wake \
             immediately too, same as a fresh registration"
        );
    }
}

/// What the current runtime's timer driver considers "now" -- shared by
/// every place in this module that needs it but doesn't already have a
/// `TimerDriver` reference at hand the way [`Sleep`] does.
fn current_time() -> StdInstant {
    Handle::current_or_fallback().shared.timer.now()
}

/// [`Instant::now`]'s source: the current runtime's clock when there is
/// one, real time otherwise (tokio's `Instant::now` works outside a
/// runtime too, so this must not panic there).
fn clock_now() -> StdInstant {
    match Handle::try_current_no_panic() {
        Some(handle) => handle.shared.timer.now(),
        None => StdInstant::now(),
    }
}

/// Freezes the current runtime's clock at its present real value --
/// `sleep`/`interval`/etc. registered afterward stop advancing on their
/// own; nothing fires until [`advance`] explicitly moves it forward, or
/// until the runtime runs out of other work. Deterministic timer tests
/// can then assert on long-timeout/interval behavior without any real
/// waiting.
///
/// **Auto-advance**, as in tokio: when `block_on`'s future is not woken,
/// no task is runnable and no `spawn_blocking` job is in flight, the
/// scheduler moves the paused clock straight to the next pending timer
/// and fires it, so `sleep(Duration::from_secs(3600)).await` on a paused
/// runtime completes at once rather than hanging. Real I/O still arrives
/// in real time from the reactor thread, so a paused test that races I/O
/// against a timeout can see the timeout win; pause only tests that are
/// timer-driven. Auto-advance runs in [`Runtime::block_on`](crate::Runtime::block_on)
/// on a current-thread runtime -- not yet in `LocalRuntime::block_on` or
/// `LocalSet::run_until`, where only explicit [`advance`] moves time.
///
/// # Panics
/// Panics if the current runtime isn't the current-thread flavor
/// (real time can't be paused for other tasks concurrently running on
/// other worker threads in a multi-threaded runtime -- matches tokio's
/// own restriction), if there is no current runtime at all, or if
/// already paused.
pub fn pause() {
    let handle = Handle::current();
    assert!(
        handle.is_current_thread(),
        "time::pause() requires the current-thread runtime flavor \
         (Builder::new_current_thread())"
    );
    handle.shared.timer.pause();
}

/// Unfreezes a clock previously frozen by [`pause`] -- `now()` goes back
/// to tracking real time. Any timer whose deadline was computed relative
/// to the frozen clock and has since fallen behind real time simply
/// fires on the next check, the same as any other now-elapsed deadline;
/// there's no special "catch-up" behavior beyond that.
///
/// # Panics
/// Panics if there is no current runtime, or if not currently paused.
pub fn resume() {
    Handle::current().shared.timer.resume();
}

/// Jumps a [`pause`]-frozen clock forward by `duration` all at once,
/// firing every timer that would have fired during that span, in order,
/// giving the scheduler a chance to actually run whatever each one woke
/// before moving on to the next. Re-checks for newly due timers fresh
/// after each firing (not from a pre-snapshotted list), so a task woken
/// partway through -- e.g. one that immediately registers another,
/// shorter sleep -- has its new deadline picked up too, as long as it
/// still falls within the advanced span.
///
/// # Panics
/// Panics if there is no current runtime, or if the clock isn't
/// currently paused.
pub async fn advance(duration: Duration) {
    let timer = Handle::current().shared.timer.clone();
    timer.advance(duration).await;
}

/// A future that resolves once at a specific [`Instant`].
pub struct Sleep {
    deadline: StdInstant,
    timer: Arc<TimerDriver>,
    id: Option<u64>,
}

impl Sleep {
    fn at(deadline: StdInstant) -> Self {
        let timer = Handle::current_or_fallback().shared.timer.clone();
        Sleep {
            deadline,
            timer,
            id: None,
        }
    }

    /// When this `Sleep` resolves, on the runtime's clock.
    pub fn deadline(&self) -> Instant {
        Instant::from_std(self.deadline)
    }

    /// Re-arms this `Sleep` to resolve at a new `deadline`, in place --
    /// useful in a loop that keeps re-scheduling the same `Sleep`
    /// (a hand-rolled retry/backoff, say), avoiding a fresh allocation
    /// each time the way dropping and calling [`sleep_until`] again
    /// would. Cancels the current timer-driver registration, if any;
    /// the next poll re-registers at the new deadline.
    pub fn reset(&mut self, deadline: Instant) {
        if let Some(id) = self.id.take() {
            self.timer.cancel(id);
        }
        self.deadline = deadline.into_std();
    }

    /// Checks whether this `Sleep`'s deadline has already passed, without
    /// polling it (and so without registering a waker if it hasn't).
    pub fn is_elapsed(&self) -> bool {
        self.timer.now() >= self.deadline
    }
}

impl Future for Sleep {
    type Output = ();

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        if self.timer.now() >= self.deadline {
            return Poll::Ready(());
        }
        match self.id {
            None => {
                let id = self.timer.register(self.deadline, cx.waker().clone());
                self.id = Some(id);
            }
            Some(id) => self.timer.update_waker(id, cx.waker().clone()),
        }
        Poll::Pending
    }
}

impl Drop for Sleep {
    fn drop(&mut self) {
        if let Some(id) = self.id {
            self.timer.cancel(id);
        }
    }
}

/// Resolves after `duration` elapses.
pub fn sleep(duration: Duration) -> Sleep {
    let timer = Handle::current_or_fallback().shared.timer.clone();
    let deadline = timer.now() + duration;
    Sleep {
        deadline,
        timer,
        id: None,
    }
}

/// Resolves at `deadline`, or immediately if it's already passed.
pub fn sleep_until(deadline: Instant) -> Sleep {
    Sleep::at(deadline.into_std())
}

/// The error [`timeout`] resolves to when the inner future didn't
/// finish in time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Elapsed;

impl std::fmt::Display for Elapsed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "deadline elapsed before the future completed")
    }
}

impl std::error::Error for Elapsed {}

/// Race `future` against a `duration`-long timer.
pub struct Timeout<F: Future> {
    future: Pin<Box<F>>,
    sleep: Sleep,
}

pub fn timeout<F: Future>(duration: Duration, future: F) -> Timeout<F> {
    Timeout {
        future: Box::pin(future),
        sleep: sleep(duration),
    }
}

/// Race `future` against a fixed `deadline`, rather than a `duration`
/// measured from now.
pub fn timeout_at<F: Future>(deadline: Instant, future: F) -> Timeout<F> {
    Timeout {
        future: Box::pin(future),
        sleep: sleep_until(deadline),
    }
}

impl<F: Future> Future for Timeout<F> {
    type Output = Result<F::Output, Elapsed>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        // `Timeout<F>` is `Unpin` regardless of `F` (its only fields are
        // `Pin<Box<F>>`, always `Unpin`, and `Sleep`, itself all-`Unpin`
        // fields), so projecting via `get_mut` needs no unsafe code.
        let this = self.get_mut();
        if let Poll::Ready(v) = this.future.as_mut().poll(cx) {
            return Poll::Ready(Ok(v));
        }
        match Pin::new(&mut this.sleep).poll(cx) {
            Poll::Ready(()) => Poll::Ready(Err(Elapsed)),
            Poll::Pending => Poll::Pending,
        }
    }
}

/// What [`Interval::tick`] does when one or more ticks were missed --
/// the caller didn't call `tick()` again until after more than one
/// `period` had already elapsed since the last one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MissedTickBehavior {
    /// Keep the original schedule and fire every missed tick back-to-
    /// back with no delay between them until caught up -- the default,
    /// and this type's behavior before `MissedTickBehavior` existed.
    /// Next deadline is always the previous scheduled deadline plus one
    /// period, regardless of how late `tick()` was actually called.
    #[default]
    Burst,
    /// Give up on the original schedule and restart it from whenever
    /// this (late) tick actually fired: next deadline is `Instant::now()
    /// + period`, measured at the moment the missed tick is finally
    /// observed, not `period` after the original schedule.
    Delay,
    /// Neither burst through nor delay-and-reset: jump straight to the
    /// next deadline that's still in the future, skipping every tick
    /// that was missed without firing any of them.
    Skip,
}

/// Fires repeatedly on a fixed period, measured from the *previous
/// scheduled* tick (not from when `tick()` returned) so ticks don't
/// drift under load the way `sleep(period)` in a loop would -- see
/// [`MissedTickBehavior`] for exactly what "measured from" means once a
/// tick has actually been missed, which the three variants there each
/// treat differently.
pub struct Interval {
    period: Duration,
    next_deadline: StdInstant,
    sleep: Option<Sleep>,
    missed_tick_behavior: MissedTickBehavior,
}

pub fn interval(period: Duration) -> Interval {
    interval_at(Instant::from_std(current_time() + period), period)
}

/// Like [`interval`], but the first tick fires at `start` instead of
/// always being derived from `Instant::now() + period` -- useful for
/// aligning several independent intervals to the same wall-clock
/// moments, or for making the first tick fire sooner (or later) than a
/// full period from now.
pub fn interval_at(start: Instant, period: Duration) -> Interval {
    assert!(period > Duration::ZERO, "interval period must be positive");
    Interval {
        period,
        next_deadline: start.into_std(),
        sleep: None,
        missed_tick_behavior: MissedTickBehavior::default(),
    }
}

impl Interval {
    pub fn missed_tick_behavior(&self) -> MissedTickBehavior {
        self.missed_tick_behavior
    }

    pub fn set_missed_tick_behavior(&mut self, behavior: MissedTickBehavior) {
        self.missed_tick_behavior = behavior;
    }

    /// The configured period between ticks.
    pub fn period(&self) -> Duration {
        self.period
    }

    /// Resets so the next tick fires one period from now, discarding
    /// whatever's currently scheduled. Unlike a tick actually delivered
    /// through [`MissedTickBehavior`], this always measures from *now*
    /// regardless of the configured behavior -- the same one-shot
    /// "restart the schedule" tokio's own `reset` documents.
    pub fn reset(&mut self) {
        self.reset_after(self.period);
    }

    /// Resets so the next tick fires immediately.
    pub fn reset_immediately(&mut self) {
        self.next_deadline = current_time();
        self.sleep = None;
    }

    /// Resets so the next tick fires `after` from now.
    pub fn reset_after(&mut self, after: Duration) {
        self.next_deadline = current_time() + after;
        self.sleep = None;
    }

    /// Resets so the next tick fires at the given absolute `deadline`.
    pub fn reset_at(&mut self, deadline: Instant) {
        self.next_deadline = deadline.into_std();
        self.sleep = None;
    }

    /// Waits for the next tick, returning the `Instant` it was
    /// scheduled for.
    pub async fn tick(&mut self) -> Instant {
        std::future::poll_fn(|cx| self.poll_tick(cx)).await
    }

    /// The `poll`-based entry point [`tick`](Self::tick) itself is just
    /// a thin `poll_fn` wrapper around -- for manual `Future`/`Stream`
    /// implementations that need to poll an `Interval` alongside other
    /// work rather than `.await`ing `tick()` directly. See
    /// `tick`'s docs for what the returned `Instant` means, and
    /// [`MissedTickBehavior`] for how the *next* deadline after this one
    /// gets computed.
    pub fn poll_tick(&mut self, cx: &mut Context<'_>) -> Poll<Instant> {
        let sleep = self
            .sleep
            .get_or_insert_with(|| Sleep::at(self.next_deadline));
        match Pin::new(sleep).poll(cx) {
            Poll::Ready(()) => {
                let fired_at = self.next_deadline;
                self.next_deadline = match self.missed_tick_behavior {
                    MissedTickBehavior::Burst => self.next_deadline + self.period,
                    MissedTickBehavior::Delay => current_time() + self.period,
                    MissedTickBehavior::Skip => {
                        let now = current_time();
                        let mut next = self.next_deadline + self.period;
                        while next <= now {
                            next += self.period;
                        }
                        next
                    }
                };
                self.sleep = None;
                Poll::Ready(Instant::from_std(fired_at))
            }
            Poll::Pending => Poll::Pending,
        }
    }
}

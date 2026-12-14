//! [`Clock`]: the "what time is it right now" source every timer
//! deadline is computed against and compared to. Real by default
//! (`Instant::now()`); [`super::pause`]/[`super::advance`] switch a
//! specific runtime's clock to a manually-driven virtual one instead,
//! for deterministic timer tests that don't want to wait on real wall
//! time.
//!
//! A paused clock's "now" is represented as a plain `Instant` (there's
//! no way to construct an arbitrary `Instant` from scratch in stable
//! `std`, only to add/subtract a `Duration` from an existing one) --
//! frozen at whatever real `Instant::now()` was at the moment `pause()`
//! was called, then only ever moved forward explicitly by `advance()`.
//! Timer deadlines themselves are always plain `Instant` values
//! regardless of which kind of "now" computed them, so nothing
//! registered before a pause (or after a resume) needs reconciling --
//! comparing an `Instant` against another `Instant` works the same
//! either way.

use std::sync::{Mutex, PoisonError};
use std::time::Instant;

pub(crate) struct Clock {
    /// `Some(virtual_now)` while paused; `None` for the default,
    /// real-time behavior.
    paused: Mutex<Option<Instant>>,
}

impl Clock {
    pub(crate) fn new() -> Self {
        Clock {
            paused: Mutex::new(None),
        }
    }

    pub(crate) fn now(&self) -> Instant {
        match *self.paused.lock().unwrap() {
            Some(virtual_now) => virtual_now,
            None => Instant::now(),
        }
    }

    pub(crate) fn is_paused(&self) -> bool {
        self.paused.lock().unwrap().is_some()
    }

    /// Freezes the clock at the current real time. Returns `false`, and
    /// changes nothing, if it is already paused. The caller panics on
    /// that misuse after releasing its own locks, so none is poisoned.
    pub(crate) fn pause(&self) -> bool {
        let mut guard = self.paused.lock().unwrap_or_else(PoisonError::into_inner);
        if guard.is_some() {
            return false;
        }
        *guard = Some(Instant::now());
        true
    }

    /// Unfreezes the clock -- `now()` goes back to tracking real time.
    /// Any timer whose deadline was computed relative to the frozen
    /// virtual clock and has since fallen behind real time simply fires
    /// on the next check, the same as any other now-elapsed deadline;
    /// there's no special "catch-up" behavior beyond that.
    ///
    /// Returns `false`, and changes nothing, if the clock is not paused.
    pub(crate) fn resume(&self) -> bool {
        self.paused
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
            .is_some()
    }

    /// Moves a paused clock forward to `instant` and returns the
    /// resulting "now"; `None` (and no change) if the clock isn't
    /// paused. Never moves it backwards. Unlike [`set`](Self::set) this
    /// doesn't panic, because auto-advance runs from the scheduler loop,
    /// which must not take the runtime down over a `resume()` that raced
    /// it.
    pub(crate) fn advance_to(&self, instant: Instant) -> Option<Instant> {
        let mut guard = self.paused.lock().unwrap_or_else(PoisonError::into_inner);
        let now = (*guard)?;
        let next = now.max(instant);
        *guard = Some(next);
        Some(next)
    }

    /// Moves the frozen virtual clock directly to `instant`. Returns
    /// `false`, and changes nothing, if the clock is not paused (a
    /// `resume()` raced the caller). The caller decides what that means;
    /// asserting here would poison `paused` for every later reader.
    pub(crate) fn set(&self, instant: Instant) -> bool {
        let mut guard = self.paused.lock().unwrap_or_else(PoisonError::into_inner);
        if guard.is_none() {
            return false;
        }
        *guard = Some(instant);
        true
    }
}

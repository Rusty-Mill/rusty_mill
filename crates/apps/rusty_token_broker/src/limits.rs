//! Per-bearer mint limits: a sliding hour and a live-token cap. Pure state
//! driven by a caller-supplied `now`; no clock, no I/O.
//!
//! A mint is [`reserve`](Limiter::reserve)d before GitHub is called, so
//! concurrent requests cannot both pass a cap that only one fits under, and
//! then [`commit`](Limiter::commit)ted on success or
//! [`release`](Limiter::release)d on failure. Only committed mints count
//! afterwards.

use std::collections::{HashMap, VecDeque};

/// Mints allowed per bearer in the sliding window.
pub const HOURLY_CAP: usize = 30;
/// Live tokens allowed per bearer.
pub const LIVE_CAP: usize = 10;
/// The sliding window, in seconds.
pub const WINDOW_SECS: i64 = 3600;

/// Which cap refused a mint, and when to try again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Denied {
    /// The sliding-hour cap; retry after this many seconds.
    Hourly(u64),
    /// The live-token cap; retry after this many seconds.
    Live(u64),
}

#[derive(Default)]
struct Entry {
    /// Times of successful mints, oldest first.
    mints: VecDeque<i64>,
    /// Expiry times of minted tokens.
    live: Vec<i64>,
    /// Mints in flight.
    pending: usize,
}

/// Mint counters for every bearer, in memory.
pub struct Limiter {
    hourly_cap: usize,
    live_cap: usize,
    entries: HashMap<String, Entry>,
}

impl Default for Limiter {
    fn default() -> Self {
        Self::new(HOURLY_CAP, LIVE_CAP)
    }
}

fn retry_secs(at: i64, now: i64) -> u64 {
    u64::try_from((at - now).max(1)).unwrap_or(1)
}

impl Limiter {
    /// A limiter with explicit caps ([`Limiter::default`] uses 30 and 10).
    pub fn new(hourly_cap: usize, live_cap: usize) -> Self {
        Self {
            hourly_cap,
            live_cap,
            entries: HashMap::new(),
        }
    }

    /// Check both caps for `bearer` at `now` and, if they allow, hold a place
    /// for one mint. The hourly cap is checked first.
    ///
    /// # Errors
    /// [`Denied`] with the seconds until a place frees up.
    pub fn reserve(&mut self, bearer: &str, now: i64) -> Result<(), Denied> {
        let e = self.entries.entry(bearer.to_string()).or_default();
        while e.mints.front().is_some_and(|t| now - *t >= WINDOW_SECS) {
            e.mints.pop_front();
        }
        e.live.retain(|exp| *exp > now);
        if e.mints.len() + e.pending >= self.hourly_cap {
            let wait = e
                .mints
                .front()
                .map_or(1, |t| retry_secs(*t + WINDOW_SECS, now));
            return Err(Denied::Hourly(wait));
        }
        if e.live.len() + e.pending >= self.live_cap {
            let wait = e.live.iter().min().map_or(1, |exp| retry_secs(*exp, now));
            return Err(Denied::Live(wait));
        }
        e.pending += 1;
        Ok(())
    }

    /// A reserved mint succeeded: count it, and the token until `expires_at`.
    pub fn commit(&mut self, bearer: &str, now: i64, expires_at: i64) {
        let e = self.entries.entry(bearer.to_string()).or_default();
        e.pending = e.pending.saturating_sub(1);
        e.mints.push_back(now);
        e.live.push(expires_at);
    }

    /// A reserved mint failed: give the place back, counting nothing.
    pub fn release(&mut self, bearer: &str) {
        if let Some(e) = self.entries.get_mut(bearer) {
            e.pending = e.pending.saturating_sub(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hourly_window_slides() {
        let mut l = Limiter::new(2, 100);
        for t in [0, 10] {
            l.reserve("b", t).unwrap();
            l.commit("b", t, t + 3600);
        }
        assert_eq!(l.reserve("b", 20), Err(Denied::Hourly(3580)));
        // The first mint leaves the window at exactly 3600 s.
        assert_eq!(l.reserve("b", 3599), Err(Denied::Hourly(1)));
        assert!(l.reserve("b", 3600).is_ok());
    }

    #[test]
    fn live_cap_frees_on_expiry() {
        let mut l = Limiter::new(100, 2);
        for t in [0, 5] {
            l.reserve("b", t).unwrap();
            l.commit("b", t, t + 3600);
        }
        assert_eq!(l.reserve("b", 10), Err(Denied::Live(3590)));
        assert!(l.reserve("b", 3600).is_ok());
    }

    #[test]
    fn release_counts_nothing_and_bearers_are_separate() {
        let mut l = Limiter::new(1, 1);
        l.reserve("a", 0).unwrap();
        assert!(l.reserve("b", 0).is_ok());
        assert!(l.reserve("a", 0).is_err(), "pending counts against the cap");
        l.release("a");
        assert!(l.reserve("a", 0).is_ok());
    }
}

//! When the strip chip reads the inbox again (rusty_term D661): every 60 s
//! while a board is set, one read out per GUI process, and after a failure
//! twice the last delay up to 10 min, back to 60 s after a success. A
//! window whose tab is showing skips it ([`super::ui`]). Pure: the caller
//! passes the clock.

use std::time::{Duration, Instant};

/// The delay after a good read.
pub(crate) const EVERY: Duration = Duration::from_secs(60);
/// The longest delay after failures.
pub(crate) const CAP: Duration = Duration::from_secs(600);

#[derive(Debug)]
pub(crate) struct Poll {
    /// When the next read is due; `None`: at once (none yet).
    due: Option<Instant>,
    /// The delay the last read set.
    delay: Duration,
    /// A read is out.
    out: bool,
}

impl Default for Poll {
    fn default() -> Self {
        Self {
            due: None,
            delay: EVERY,
            out: false,
        }
    }
}

impl Poll {
    /// Whether to read now; if so the read is marked out.
    pub(crate) fn start(&mut self, now: Instant) -> bool {
        let go = !self.out && self.due.is_none_or(|at| now >= at);
        self.out |= go;
        go
    }

    /// When to look again; `None` while a read is out (its reply wakes
    /// the loop).
    pub(crate) fn due(&self, now: Instant) -> Option<Instant> {
        (!self.out).then(|| self.due.unwrap_or(now))
    }

    /// The read out ended: good (`ok`) or not.
    pub(crate) fn done(&mut self, now: Instant, ok: bool) {
        self.out = false;
        self.delay = if ok { EVERY } else { (self.delay * 2).min(CAP) };
        self.due = Some(now + self.delay);
    }

    /// The read out will never answer (its window went, or its tab opened):
    /// free the slot and keep the schedule.
    pub(crate) fn abandon(&mut self) {
        self.out = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: Duration = Duration::from_secs(1);

    #[test]
    fn the_first_read_is_at_once() {
        let t0 = Instant::now();
        let mut p = Poll::default();
        assert_eq!(p.due(t0), Some(t0));
        assert!(p.start(t0));
    }

    #[test]
    fn one_read_out_at_a_time() {
        let t0 = Instant::now();
        let mut p = Poll::default();
        assert!(p.start(t0));
        assert!(!p.start(t0), "a second window waits");
        assert_eq!(p.due(t0), None, "the reply wakes the loop");
        p.done(t0, true);
        assert!(!p.start(t0));
    }

    #[test]
    fn a_good_read_comes_back_in_60_s() {
        let t0 = Instant::now();
        let mut p = Poll::default();
        p.start(t0);
        p.done(t0, true);
        assert_eq!(p.due(t0), Some(t0 + EVERY));
        assert!(!p.start(t0 + EVERY - S));
        assert!(p.start(t0 + EVERY));
    }

    #[test]
    fn failures_double_the_delay_up_to_10_min_and_a_success_resets_it() {
        let mut t = Instant::now();
        let mut p = Poll::default();
        let mut delays = Vec::new();
        for _ in 0..5 {
            assert!(p.start(t));
            p.done(t, false);
            let at = p.due(t).unwrap_or(t);
            delays.push((at - t).as_secs());
            t = at;
        }
        assert_eq!(delays, [120, 240, 480, 600, 600]);
        assert!(p.start(t));
        p.done(t, true);
        assert_eq!(p.due(t), Some(t + EVERY));
        assert!(p.start(t + EVERY));
        p.done(t + EVERY, false);
        assert_eq!(
            p.due(t),
            Some(t + EVERY + 2 * EVERY),
            "doubling starts over"
        );
    }

    #[test]
    fn an_abandoned_read_frees_the_slot_and_keeps_the_schedule() {
        let t0 = Instant::now();
        let mut p = Poll::default();
        p.start(t0);
        p.done(t0, true);
        assert!(p.start(t0 + EVERY));
        p.abandon();
        assert_eq!(p.due(t0), Some(t0 + EVERY));
        assert!(p.start(t0 + EVERY), "the next window reads in its place");
    }
}

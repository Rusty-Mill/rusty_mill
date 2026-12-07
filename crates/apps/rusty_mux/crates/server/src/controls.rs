//! C23: production controls. The limits a server enforces (blocks, sessions,
//! input rate, in-memory scrollback), pure and free of I/O so they test
//! without a server; [`crate::state`] applies them and [`crate::audit`]
//! records what they refuse. A limit of 0 is no limit.

use std::fmt;
use std::time::{Duration, Instant};

/// What a server allows. The defaults are generous: a personal server never
/// meets them, a shared or login-mode one stops one account taking it all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Controls {
    /// Blocks in the whole server.
    pub blocks: usize,
    /// Blocks in the sessions one principal created.
    pub blocks_per_principal: usize,
    /// Sessions in the whole server.
    pub sessions: usize,
    /// Sessions one principal created.
    pub sessions_per_principal: usize,
    /// Bytes a client may type per second, averaged over a few seconds
    /// ([`BURST`]); a single write may exceed it once the budget is full.
    pub input_rate: u64,
    /// Lines of scrollback a new block keeps in memory (at most the
    /// terminal's own 10,000): a full block costs about 16 MB, an empty one
    /// 0.1 MB (spike 5).
    pub scrollback: usize,
    /// Whether the audit log is written, in the state directory.
    pub audit: bool,
    /// Recent API calls the server keeps for `api-history` (C67); 0 keeps
    /// none.
    pub api_history: usize,
}

/// How many seconds of [`Controls::input_rate`] a client may save up.
const BURST: u64 = 4;

impl Default for Controls {
    fn default() -> Self {
        Self {
            blocks: 1024,
            blocks_per_principal: 256,
            sessions: 256,
            sessions_per_principal: 64,
            input_rate: 4 << 20,
            scrollback: rusty_term_core::SCROLLBACK_MAX,
            audit: true,
            api_history: 256,
        }
    }
}

/// A limit that refused a request: what, and how many the limit allows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limit {
    pub what: &'static str,
    pub max: u64,
}

impl fmt::Display for Limit {
    /// `limit_reached(blocks): at most 1024`, the failure reason a client
    /// matches on its prefix.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "limit_reached({}): at most {}", self.what, self.max)
    }
}

fn over(what: &'static str, max: usize, held: usize) -> Result<(), Limit> {
    if max != 0 && held >= max {
        return Err(Limit {
            what,
            max: max as u64,
        });
    }
    Ok(())
}

impl Controls {
    /// Whether one more block fits, with `all` blocks in the server and
    /// `mine` in the sessions its principal created.
    pub fn check_block(&self, all: usize, mine: usize) -> Result<(), Limit> {
        over("blocks", self.blocks, all)?;
        over("blocks-per-principal", self.blocks_per_principal, mine)
    }

    /// Whether one more session fits, as [`Self::check_block`].
    pub fn check_session(&self, all: usize, mine: usize) -> Result<(), Limit> {
        over("sessions", self.sessions, all)?;
        over("sessions-per-principal", self.sessions_per_principal, mine)
    }

    /// The scrollback a new block keeps in memory, never past the terminal's.
    pub fn scrollback_lines(&self) -> usize {
        match self.scrollback {
            0 => rusty_term_core::SCROLLBACK_MAX,
            n => n.min(rusty_term_core::SCROLLBACK_MAX),
        }
    }
}

/// One client's input budget: a token bucket of [`BURST`] seconds.
#[derive(Debug, Clone, Copy)]
pub struct Bucket {
    tokens: f64,
    at: Instant,
}

impl Bucket {
    /// A full bucket as of `now`.
    pub fn new(controls: &Controls, now: Instant) -> Self {
        Self {
            tokens: Self::cap(controls),
            at: now,
        }
    }

    fn cap(controls: &Controls) -> f64 {
        controls.input_rate as f64 * BURST as f64
    }

    /// Spends `bytes` as of `now`, or refuses with the wait until it fits.
    /// A write past the whole bucket needs it full and empties it.
    pub fn take(
        &mut self,
        controls: &Controls,
        now: Instant,
        bytes: usize,
    ) -> Result<(), Duration> {
        if controls.input_rate == 0 {
            return Ok(());
        }
        let rate = controls.input_rate as f64;
        let elapsed = now.saturating_duration_since(self.at).as_secs_f64();
        self.at = now;
        self.tokens = (self.tokens + elapsed * rate).min(Self::cap(controls));
        let need = (bytes as f64).min(Self::cap(controls));
        if self.tokens < need {
            return Err(Duration::from_secs_f64((need - self.tokens) / rate));
        }
        self.tokens -= need;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The bucket size is computed in `f64`, so no accepted rate overflows.
    #[test]
    fn the_input_bucket_is_safe_over_every_accepted_rate() {
        let rate = |input_rate| Controls {
            input_rate,
            ..Controls::default()
        };
        let default = Controls::default();
        assert_eq!(
            Bucket::cap(&default),
            default.input_rate as f64 * BURST as f64
        );
        for input_rate in [1, u64::MAX / BURST + 1, u64::MAX] {
            let cap = Bucket::cap(&rate(input_rate));
            assert!(cap.is_finite() && cap >= input_rate as f64, "{input_rate}");
        }
        let huge = rate(u64::MAX);
        let now = Instant::now();
        let mut bucket = Bucket::new(&huge, now);
        assert_eq!(bucket.take(&huge, now, 1 << 20), Ok(()));
        // Zero stays unlimited.
        let off = rate(0);
        assert_eq!(Bucket::new(&off, now).take(&off, now, usize::MAX), Ok(()));
    }

    #[test]
    fn a_full_server_refuses_one_more_block_and_names_the_limit() {
        let c = Controls {
            blocks: 2,
            ..Controls::default()
        };
        assert_eq!(c.check_block(1, 0), Ok(()));
        let refused = c.check_block(2, 0).unwrap_err();
        assert_eq!(refused.to_string(), "limit_reached(blocks): at most 2");
    }

    #[test]
    fn a_principal_is_held_to_its_own_share() {
        let c = Controls {
            blocks_per_principal: 3,
            ..Controls::default()
        };
        assert_eq!(c.check_block(10, 2), Ok(()));
        assert_eq!(
            c.check_block(10, 3).unwrap_err().what,
            "blocks-per-principal"
        );
        let s = Controls {
            sessions_per_principal: 1,
            ..Controls::default()
        };
        assert_eq!(
            s.check_session(5, 1).unwrap_err().what,
            "sessions-per-principal"
        );
    }

    #[test]
    fn zero_is_no_limit() {
        let c = Controls {
            blocks: 0,
            blocks_per_principal: 0,
            sessions: 0,
            sessions_per_principal: 0,
            input_rate: 0,
            ..Controls::default()
        };
        assert_eq!(c.check_block(usize::MAX, usize::MAX), Ok(()));
        assert_eq!(c.check_session(usize::MAX, usize::MAX), Ok(()));
        let now = Instant::now();
        assert_eq!(Bucket::new(&c, now).take(&c, now, usize::MAX), Ok(()));
    }

    #[test]
    fn scrollback_never_passes_the_terminals_own() {
        let big = Controls {
            scrollback: usize::MAX,
            ..Controls::default()
        };
        assert_eq!(big.scrollback_lines(), rusty_term_core::SCROLLBACK_MAX);
        let small = Controls {
            scrollback: 100,
            ..Controls::default()
        };
        assert_eq!(small.scrollback_lines(), 100);
    }

    #[test]
    fn input_spends_the_budget_and_refills_with_time() {
        let c = Controls {
            input_rate: 100,
            ..Controls::default()
        };
        let t0 = Instant::now();
        let mut b = Bucket::new(&c, t0);
        assert_eq!(b.take(&c, t0, 400), Ok(()));
        let wait = b.take(&c, t0, 50).unwrap_err();
        assert_eq!(wait, Duration::from_millis(500));
        assert_eq!(b.take(&c, t0 + Duration::from_millis(500), 50), Ok(()));
    }

    #[test]
    fn a_write_past_the_whole_bucket_needs_it_full() {
        let c = Controls {
            input_rate: 10,
            ..Controls::default()
        };
        let t0 = Instant::now();
        let mut b = Bucket::new(&c, t0);
        assert_eq!(
            b.take(&c, t0, 1_000_000),
            Ok(()),
            "full bucket takes one big write"
        );
        assert!(b.take(&c, t0, 1_000_000).is_err(), "and is then empty");
    }
}

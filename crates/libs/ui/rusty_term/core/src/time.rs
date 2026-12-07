//! The engine's clock.
//!
//! On every target but `wasm32-unknown-unknown` this is `std::time::Instant`,
//! unchanged. That target has no clock, and `Instant::now()` there panics, so
//! decoding a checkpoint or running a sync-output sequence would trap. There
//! `Instant` is a counter the embedder moves with [`set_now`] (a web page
//! passes `performance.now()` before each batch of bytes). It only ever moves
//! forward, and without a call it stands still, which the engine's timers
//! read as "no time has passed".

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
pub use std::time::Instant;

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub use stand_in::{Instant, set_now};

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod stand_in {
    use std::{
        ops::{Add, Sub},
        sync::atomic::{AtomicU64, Ordering::Relaxed},
        time::Duration,
    };

    static NOW_NS: AtomicU64 = AtomicU64::new(0);

    /// Move the clock to `nanos` since the embedder's origin. A smaller
    /// value than the last is ignored.
    pub fn set_now(nanos: u64) {
        NOW_NS.fetch_max(nanos, Relaxed);
    }

    /// A point on the embedder's clock.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
    pub struct Instant(u64);

    fn nanos(d: Duration) -> u64 {
        u64::try_from(d.as_nanos()).unwrap_or(u64::MAX)
    }

    impl Instant {
        /// The clock as last set.
        pub fn now() -> Self {
            Self(NOW_NS.load(Relaxed))
        }
        /// Time since `earlier`, zero if it is later.
        pub fn saturating_duration_since(&self, earlier: Self) -> Duration {
            Duration::from_nanos(self.0.saturating_sub(earlier.0))
        }
        /// Time since `earlier`, zero if it is later (as std's does since 1.60).
        pub fn duration_since(&self, earlier: Self) -> Duration {
            self.saturating_duration_since(earlier)
        }
        /// Time since this instant.
        pub fn elapsed(&self) -> Duration {
            Self::now().saturating_duration_since(*self)
        }
        /// This instant moved back by `d`, or `None` before the origin.
        pub fn checked_sub(&self, d: Duration) -> Option<Self> {
            self.0.checked_sub(nanos(d)).map(Self)
        }
    }

    impl Add<Duration> for Instant {
        type Output = Self;
        fn add(self, d: Duration) -> Self {
            Self(self.0.saturating_add(nanos(d)))
        }
    }

    impl Sub<Instant> for Instant {
        type Output = Duration;
        fn sub(self, earlier: Self) -> Duration {
            self.saturating_duration_since(earlier)
        }
    }
}

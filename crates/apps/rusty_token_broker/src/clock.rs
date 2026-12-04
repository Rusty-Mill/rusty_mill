//! Time source, injectable so tests control the hourly window and expiry.

use std::time::{SystemTime, UNIX_EPOCH};

/// Seconds since the Unix epoch, from wherever the broker is told to look.
pub trait Clock: Send + Sync {
    /// Current time in whole seconds since 1970-01-01T00:00:00Z.
    fn now_unix(&self) -> i64;
}

/// The wall clock.
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now_unix(&self) -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
    }
}

/// Parse an RFC 3339 timestamp to Unix seconds.
///
/// # Errors
/// A message naming the problem when `s` is not RFC 3339.
pub fn parse_rfc3339(s: &str) -> Result<i64, String> {
    rusty_time::DateTime::parse(s)
        .map(|d| d.timestamp())
        .map_err(|e| format!("{s:?} is not an RFC 3339 time: {e}"))
}

/// Render Unix seconds as `YYYY-MM-DDTHH:MM:SSZ`.
pub fn format_rfc3339(secs: i64) -> String {
    rusty_time::DateTime::from_unix_secs(secs)
        .map_or_else(|_| "1970-01-01T00:00:00Z".to_string(), |d| d.to_iso8601())
}

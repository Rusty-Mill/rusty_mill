use crate::{DocPath, Error, ReportPath, Ts};
use std::collections::BTreeMap;

/// How often one path was read, for the go/no-go rule ("views rarely read").
/// Holds the path, a count and a time, never content or who read it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadCount {
    pub path: String,
    pub reads: u64,
    pub last_at: Ts,
}

/// Read telemetry port: paths and counts only. Separate from [`crate::ReportStore`]
/// so existing adapters are unaffected.
pub trait ReadLog {
    /// Counts one read of `path` at `now`. `path` must be a valid document or
    /// report path ([`check_read_path`]); anything else is [`Error::BadPath`]
    /// or [`Error::Reserved`], so only well-formed paths reach the log.
    fn record_read(&mut self, path: &str, now: Ts) -> Result<(), Error>;
    /// Every counted path, sorted by path.
    fn read_counts(&self) -> Result<Vec<ReadCount>, Error>;
}

/// Accepts only a well-formed document or report path.
///
/// # Errors
/// The [`DocPath::parse`] error when the path is neither kind.
pub fn check_read_path(path: &str) -> Result<(), Error> {
    match ReportPath::parse(path) {
        Ok(_) => Ok(()),
        Err(Error::NotAReportPath(_)) => DocPath::parse(path).map(drop),
        Err(e) => Err(e),
    }
}

/// In-memory [`ReadLog`]: the reference adapter and test double.
#[derive(Debug, Default, Clone)]
pub struct MemReadLog(BTreeMap<String, (u64, Ts)>);

impl ReadLog for MemReadLog {
    fn record_read(&mut self, path: &str, now: Ts) -> Result<(), Error> {
        check_read_path(path)?;
        let e = self.0.entry(path.to_owned()).or_default();
        *e = (e.0 + 1, e.1.max(now));
        Ok(())
    }

    fn read_counts(&self) -> Result<Vec<ReadCount>, Error> {
        let one = |(path, &(reads, last_at)): (&String, &(u64, Ts))| ReadCount {
            path: path.clone(),
            reads,
            last_at,
        };
        Ok(self.0.iter().map(one).collect())
    }
}

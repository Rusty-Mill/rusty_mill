use crate::{DocPath, Error, Report, ReportPath, Snapshot, Ts};

/// Per-path monotonic revision number. Revision `n`'s parent is `n - 1`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RevId(pub u64);

/// One immutable version of a document. `hash` is the hex SHA-256 of the body
/// and doubles as an etag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rev {
    pub id: RevId,
    pub parent: Option<RevId>,
    pub hash: String,
    pub at: Ts,
}

/// An authored document at one revision. Raw or compiled markdown is a render
/// mode of the same `body`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Document {
    pub path: DocPath,
    pub rev: Rev,
    pub body: String,
}

/// The one storage port for authored documents. The editor, the mount and the
/// MCP surface depend only on this; SQLite or a file tree are adapters.
pub trait DocStore {
    /// Every document path under `prefix` (use `""` for all), sorted.
    fn list(&self, prefix: &str) -> Vec<DocPath>;
    /// The document at `ts` (or its head when `None`). An adapter with no
    /// history, such as a plain file tree, returns [`Error::Unsupported`] for `Some`.
    fn read(&self, path: &DocPath, ts: Option<Ts>) -> Result<Document, Error>;
    /// Appends a revision. `base` must equal the current head id (`None` to create),
    /// otherwise [`Error::Conflict`]: compare-and-set, never overwrite.
    fn write(
        &mut self,
        path: &DocPath,
        body: &str,
        base: Option<RevId>,
        now: Ts,
    ) -> Result<Rev, Error>;
    /// Full revision history, oldest first (empty if the adapter keeps none).
    fn history(&self, path: &DocPath) -> Vec<Rev>;
}

/// Reports and their pushed snapshots. Separate from documents on purpose.
/// Reports render from here, never from live calls.
pub trait ReportStore {
    /// Registers or replaces a report.
    fn put_report(&mut self, report: Report);
    /// A report by path.
    fn report(&self, path: &ReportPath) -> Option<Report>;
    /// Every report path, sorted.
    fn reports(&self) -> Vec<ReportPath>;
    /// The stored snapshot for a query key, if any.
    fn snapshot(&self, key: &str) -> Option<Snapshot>;
    /// Replaces the snapshot for a query key.
    fn put_snapshot(&mut self, key: &str, snap: Snapshot);
}

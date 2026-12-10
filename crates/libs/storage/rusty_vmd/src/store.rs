use crate::{DocPath, Error, Snapshot, Ts};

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

/// The storage port for authored documents. The mount and MCP surface depend
/// only on this; SQLite, a file tree or a multi-store are adapters.
pub trait DocStore {
    /// Every document path under `prefix` (use `""` for all), sorted.
    fn list(&self, prefix: &str) -> Vec<DocPath>;
    /// The newest revision metadata, or `None` if the path has no document.
    fn head(&self, path: &DocPath) -> Option<Rev>;
    /// Body at the newest revision with `at <= ts` (or the head when `ts` is `None`).
    fn read(&self, path: &DocPath, ts: Option<Ts>) -> Result<String, Error>;
    /// Appends a revision. `base` must equal the current head id (`None` to create),
    /// otherwise [`Error::Conflict`]: compare-and-set, never overwrite.
    fn write(
        &mut self,
        path: &DocPath,
        body: &str,
        base: Option<RevId>,
        now: Ts,
    ) -> Result<Rev, Error>;
    /// Full revision history, oldest first.
    fn history(&self, path: &DocPath) -> Vec<Rev>;
}

/// The port for pushed source state. Views render from here, never from live calls.
pub trait SnapshotStore {
    /// The stored snapshot for a query key, if any.
    fn snapshot(&self, key: &str) -> Option<Snapshot>;
    /// Replaces the snapshot for a query key.
    fn put_snapshot(&mut self, key: &str, snap: Snapshot);
}

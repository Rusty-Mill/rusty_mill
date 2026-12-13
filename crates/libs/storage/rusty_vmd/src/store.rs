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

impl Rev {
    /// A revision for adapters that keep no history: the id is the first 8
    /// bytes of the body's SHA-256, so it changes exactly when the content does.
    pub fn derived(body: &str, at: Ts) -> Self {
        let hash = crate::mem::hash_hex(body);
        let id = u64::from_str_radix(&hash[..16], 16).unwrap_or_default();
        Self {
            id: RevId(id),
            parent: None,
            hash,
            at,
        }
    }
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
    fn list(&self, prefix: &str) -> Result<Vec<DocPath>, Error>;
    /// The document at `ts` (or its head when `None`). An adapter with no
    /// history, such as a plain file tree, returns [`Error::Unsupported`] for `Some`.
    fn read(&self, path: &DocPath, ts: Option<Ts>) -> Result<Document, Error>;
    /// Appends a revision. `base` must equal the current head id (`None` to create),
    /// otherwise [`Error::Conflict`]: compare-and-set, never overwrite. A path
    /// that is a proper ancestor or descendant of an existing one (see
    /// [`crate::conflicts`]) is [`Error::PathConflict`].
    fn write(
        &mut self,
        path: &DocPath,
        body: &str,
        base: Option<RevId>,
        now: Ts,
    ) -> Result<Rev, Error>;
    /// Full revision history, oldest first (empty if the adapter keeps none).
    fn history(&self, path: &DocPath) -> Result<Vec<Rev>, Error>;
}

/// Reports and their pushed snapshots. Separate from documents on purpose.
/// Reports render from here, never from live calls. Every method is fallible so
/// a durable adapter can surface I/O errors ([`Error::Io`]) instead of hiding them.
pub trait ReportStore {
    /// Registers or replaces a report; [`Error::PathConflict`] under the same
    /// file/directory rule as documents.
    fn put_report(&mut self, report: Report) -> Result<(), Error>;
    /// A report by path.
    fn report(&self, path: &ReportPath) -> Result<Option<Report>, Error>;
    /// Every report path, sorted.
    fn reports(&self) -> Result<Vec<ReportPath>, Error>;
    /// The stored snapshot for a query key, if any.
    fn snapshot(&self, key: &str) -> Result<Option<Snapshot>, Error>;
    /// Replaces the snapshot for a query key.
    fn put_snapshot(&mut self, key: &str, snap: Snapshot) -> Result<(), Error>;
}

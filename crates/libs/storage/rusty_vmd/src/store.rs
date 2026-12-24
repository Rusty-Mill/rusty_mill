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

/// One document to move: from a live document to another path (D1110).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Move {
    pub from: DocPath,
    /// The head `from` must still have.
    pub from_base: RevId,
    pub to: DocPath,
    /// The head `to` must still have; `None` when nothing may be there.
    pub to_base: Option<RevId>,
}

impl Move {
    /// Refuses moves that name a path twice, as every adapter must.
    ///
    /// # Errors
    /// [`Error::BadPath`] with that path.
    pub fn check_distinct(moves: &[Move]) -> Result<(), Error> {
        let mut seen = std::collections::BTreeSet::new();
        let mut paths = moves.iter().flat_map(|m| [&m.from, &m.to]);
        match paths.find(|p| !seen.insert(*p)) {
            Some(twice) => Err(Error::BadPath(twice.to_string())),
            None => Ok(()),
        }
    }
}

/// The one storage port for authored documents. The editor, the mount and the
/// MCP surface depend only on this; SQLite or a file tree are adapters.
pub trait DocStore {
    /// Every document path under `prefix` (use `""` for all), sorted.
    fn list(&self, prefix: &str) -> Result<Vec<DocPath>, Error>;
    /// The document at `ts` (or its head when `None`). An adapter with no
    /// history, such as a plain file tree, returns [`Error::Unsupported`] for `Some`.
    fn read(&self, path: &DocPath, ts: Option<Ts>) -> Result<Document, Error>;
    /// Appends a revision. `base` must equal the current head id (`None` to create,
    /// also over a deleted document, whose revision numbers go on),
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
    /// Full revision history, oldest first (empty if the adapter keeps none). A
    /// deletion is a revision too, with the hash of the empty body.
    fn history(&self, path: &DocPath) -> Result<Vec<Rev>, Error>;

    /// Deletes the document, keeping its history (D1110): it is no longer
    /// listed or read, and earlier revisions stay. `base` must be its head.
    ///
    /// # Errors
    /// [`Error::Conflict`], [`Error::NotFound`], and [`Error::Unsupported`] (the
    /// default) for an adapter that could not recover what it deleted.
    fn delete(&mut self, path: &DocPath, base: RevId, now: Ts) -> Result<(), Error> {
        let _ = (path, base, now);
        Err(Error::Unsupported("delete"))
    }

    /// Moves documents in one step, all or none (D1110): each `to` gets a new
    /// revision with the content of its `from`, and each `from` is deleted.
    /// Returns the new revision of each `to`, in order. No path may be named
    /// twice.
    ///
    /// # Errors
    /// [`Error::Conflict`] when a base is stale, [`Error::PathConflict`] under
    /// the file/directory rule, [`Error::BadPath`] for a path named twice,
    /// [`Error::NotFound`], and [`Error::Unsupported`] (the default).
    fn move_all(&mut self, moves: &[Move], now: Ts) -> Result<Vec<Rev>, Error> {
        let _ = (moves, now);
        Err(Error::Unsupported("move"))
    }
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
    /// Removes the reports at `paths`, all or none: on an error nothing was
    /// removed. Returns how many existed (a missing path is not an error). Their
    /// snapshots are left (keyed by query, which another report may share).
    ///
    /// # Errors
    /// [`Error::Unsupported`] (the default) for an adapter that cannot remove, and
    /// [`Error::Io`] for a durable adapter that failed.
    fn remove_reports(&mut self, paths: &[ReportPath]) -> Result<usize, Error> {
        let _ = paths;
        Err(Error::Unsupported("remove_reports"))
    }
    /// Every report path, sorted.
    fn reports(&self) -> Result<Vec<ReportPath>, Error>;
    /// The stored snapshot for a query key, if any.
    fn snapshot(&self, key: &str) -> Result<Option<Snapshot>, Error>;
    /// Replaces the snapshot for a query key.
    fn put_snapshot(&mut self, key: &str, snap: Snapshot) -> Result<(), Error>;
}

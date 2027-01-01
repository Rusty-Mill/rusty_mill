//! SQLite [`DocStore`] adapter for `rusty_vmd`.
//!
//! The restart-durable store the files adapter's design calls for.
//!
//! - **Durable, non-reusing revisions.** Each path has a monotonic revision
//!   counter stored with its rows, so a token that is no longer current (for
//!   example one taken before A -> B -> A) is stale ([`Error::Conflict`]), the
//!   same as `MemStore`. A restart on the same file keeps the counter, so the
//!   current token stays valid and an old one stays stale.
//! - **Full history.** Every write appends a row; nothing is overwritten.
//!   `read` at a timestamp returns the newest revision at or before it. A
//!   deletion is a row too, and a move is a deletion and a write in one
//!   transaction (D1110).
//! - **Formats.** Documents are format 2. [`SqliteStore::open`] moves a format 1
//!   database to it, after copying the file to `<path>.v1.bak`; a read-only
//!   open reads either. Older builds refuse format 2.
//! - **Looking back.** [`SqliteStore::records`], [`SqliteStore::removed`],
//!   [`SqliteStore::revision`] and [`SqliteStore::restore`] (D1111); the
//!   `vmd_history` example is the command over them.
//! - **Atomic writes.** The conflict checks, the compare-and-set and the insert
//!   run in one `IMMEDIATE` transaction, so two writers on one database file
//!   cannot both publish from the same base.
//! - **Single writer (cooperative).** [`SqliteStore::open_leased`] takes an exclusive OS lock on
//!   `<db>.lock`; a second opener is read-only ([`Access`]). The OS releases the lock
//!   when its holder dies, so a crash leaves no stale lease. Compare-and-set above
//!   still fences writers that do not use the lease.
//! - **File/directory rule.** Enforced with indexed lookups (each ancestor, and
//!   the `path/` range), the same rule as [`rusty_vmd::conflicts`].
//!
//! - **Owns its database file.** [`SqliteStore::open`] never writes to a file it
//!   does not own. Ownership is verified on the opened connection inside the
//!   same `IMMEDIATE` transaction that creates the schema (so initialisation is
//!   serialized and cannot be raced), and `doc_rev` must match exactly: columns,
//!   types, constraints, the `(path, rev)` key and `WITHOUT ROWID`. Before
//!   that, a cheap look at the file header (`application_id`, `user_version`)
//!   refuses most foreign files early, without opening them. A missing or
//!   zero-length file, or an initialised SQLite file with no tables, is a new
//!   store; anything else must carry this crate's `application_id` and exact
//!   schema or it is refused. A refused file is left byte-for-byte unchanged,
//!   with no `-wal` or `-shm` sidecar. If the path is swapped for a foreign WAL
//!   database after the early check, the opened connection is set not to
//!   checkpoint on close, so the refusal rewrites neither the main file nor its
//!   WAL (the sidecar files may be left as they were found).
//! - **Rollback journal, not WAL.** The journal mode stays `DELETE`, so after
//!   every commit the main file alone is the whole database and its header
//!   stays authoritative for the early check.
//! - **Read-only open.** [`SqliteStore::open_read_only`] and
//!   [`SqliteReports::open_read_only`] require a database that stays in
//!   rollback-journal mode, as this crate leaves it. The WAL check runs once,
//!   before SQLite opens the file: if another program switches the database to
//!   WAL after that check, `-wal` and `-shm` sidecars can be created. Given that
//!   precondition, they open an existing database with SQLite's
//!   read-only flag and never create, initialise or migrate one. They refuse,
//!   leaving the bytes as they were and adding no file: a missing or empty file,
//!   anything that is not this crate's database of that kind, an unexpected
//!   schema or version, a database in WAL mode or with a `-wal` file beside it
//!   (so no `-wal` or `-shm` is ever created, removed or checkpointed), and one
//!   left with a hot journal by a writer that died, which only a read-write open
//!   can recover. A store another process is writing can be read: each call sees
//!   the last commit, never an uncommitted row; a call that meets a commit in
//!   progress waits up to five seconds and then fails, and a reader holds the
//!   writer's commit up only while a call runs. Writing through such a store
//!   fails. The checks look at the path before SQLite opens it, so they do not
//!   defend against the file being swapped in between.
//! - **Existing writable open.** [`SqliteStore::open_existing`] makes the same
//!   checks and writes, but takes format 2 only, so it never upgrades a store.
//!   As a writer, it recovers a hot journal.
//! - **Portable copy.** While no write is in flight (the store is idle or
//!   closed), copying the database file is a consistent snapshot; there is no
//!   sidecar to carry along. Otherwise use SQLite's online backup or
//!   `VACUUM INTO`. A restored copy is a *different lineage*: its revision
//!   numbers can diverge from the original's, so drop every open store and
//!   token for the old file and reopen the restored one before writing.
//!
//! Timestamps are stored as `i64`; a `Ts` above `i64::MAX` is refused on write.
//!
//! Reports live in their own database, [`SqliteReports`] (a [`rusty_vmd::ReportStore`]),
//! with its own `application_id` and the same ownership rules: documents and
//! reports stay separate stores, as in the port.

mod history;
mod lease;
mod read_only;
mod reports;

pub use history::{Change, Record};
pub use lease::Access;
use read_only::Mode;
pub use reports::SqliteReports;

use rusty_sqlite::rusqlite::config::DbConfig;
use rusty_sqlite::rusqlite::OpenFlags;
use rusty_sqlite::rusqlite::{self, params, OptionalExtension, Row, TransactionBehavior};
use rusty_sqlite::{Connection, OpenOptions};
use rusty_vmd::{DocPath, DocStore, Document, Error, Move, Rev, RevId, Ts};
use std::fs::File;
use std::io::{ErrorKind, Read, Write};
use std::path::Path;

/// What a database this crate owns looks like: its `application_id`, its
/// `user_version` and the exact `CREATE TABLE` text of every table (name, SQL).
pub(crate) struct Schema {
    pub(crate) app_id: u32,
    pub(crate) version: u32,
    pub(crate) tables: &'static [(&'static str, &'static str)],
    /// The format before this one, which a read-only open still reads.
    pub(crate) older: Option<&'static Schema>,
    /// Moves a database of `older` to this format, inside the open transaction.
    pub(crate) upgrade: fn(&rusqlite::Connection, &Schema) -> Result<(), Error>,
}

impl Schema {
    /// This format or the older one, whichever `version` is.
    pub(crate) fn at(&self, version: i64) -> Option<&Schema> {
        if version == i64::from(self.version) {
            return Some(self);
        }
        self.older.and_then(|older| older.at(version))
    }
}

const DOCS_APP_ID: u32 = 0x564D_4453; // "VMDS"

const DOCS: Schema = Schema {
    app_id: DOCS_APP_ID,
    version: 2,
    older: Some(&DOCS_V1),
    upgrade: upgrade_docs,
    tables: &[(
        "doc_rev",
        "CREATE TABLE doc_rev (
    path    TEXT    NOT NULL,
    rev     INTEGER NOT NULL,
    parent  INTEGER,
    hash    TEXT    NOT NULL,
    at      INTEGER NOT NULL,
    body    TEXT    NOT NULL,
    deleted INTEGER NOT NULL DEFAULT 0,
    moved   TEXT,
    PRIMARY KEY (path, rev)
) WITHOUT ROWID;",
    )],
};

/// The documents format before deletions: every path is live.
const DOCS_V1: Schema = Schema {
    app_id: DOCS_APP_ID,
    version: 1,
    older: None,
    upgrade: no_upgrade,
    tables: &[(
        "doc_rev",
        "CREATE TABLE doc_rev (
    path   TEXT    NOT NULL,
    rev    INTEGER NOT NULL,
    parent INTEGER,
    hash   TEXT    NOT NULL,
    at     INTEGER NOT NULL,
    body   TEXT    NOT NULL,
    PRIMARY KEY (path, rev)
) WITHOUT ROWID;",
    )],
};

const COLS: &str = "rev, parent, hash, at, body";

/// A SQLite database as a [`DocStore`].
pub struct SqliteStore {
    conn: rusqlite::Connection,
    /// Held while this store is the database's leased writer; see [`Access`].
    _lease: Option<std::fs::File>,
}

pub(crate) fn io(e: impl std::fmt::Display) -> Error {
    Error::Io(e.to_string())
}

pub(crate) fn int(n: u64) -> Result<i64, Error> {
    i64::try_from(n).map_err(|_| Error::Io(format!("{n} is out of range")))
}

pub(crate) fn uint(n: i64) -> Result<u64, Error> {
    u64::try_from(n).map_err(|_| Error::Io(format!("corrupt row: {n} is negative")))
}

/// The revision and body in `row` (columns as in [`COLS`]).
fn rev_row(row: &Row<'_>) -> rusqlite::Result<(i64, Option<i64>, String, i64, String)> {
    Ok((
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        row.get(3)?,
        row.get(4)?,
    ))
}

fn document(
    path: &DocPath,
    raw: (i64, Option<i64>, String, i64, String),
) -> Result<Document, Error> {
    let (id, parent, hash, at, body) = raw;
    let parent = parent.map(|p| uint(p).map(RevId)).transpose()?;
    let rev = Rev {
        id: RevId(uint(id)?),
        parent,
        hash,
        at: uint(at)?,
    };
    Ok(Document {
        path: path.clone(),
        rev,
        body,
    })
}

/// The first path in `table` (keyed by `col`) that is an ancestor or
/// descendant of `p`, among the rows `keep` accepts. `table`, `col` and `keep`
/// are this crate's own constants.
pub(crate) fn conflicting(
    conn: &rusqlite::Connection,
    table: &str,
    col: &str,
    p: &str,
    keep: &str,
) -> Result<Option<String>, Error> {
    let ancestors = p.match_indices('/').map(|(i, _)| &p[..i]);
    for a in ancestors {
        let hit = conn.query_row(
            &format!("SELECT {col} FROM {table} WHERE {col} = ?1 AND {keep} LIMIT 1"),
            [a],
            |r| r.get(0),
        );
        if let Some(found) = hit.optional().map_err(io)? {
            return Ok(Some(found));
        }
    }
    // Descendants sort in [`p/`, `p0`): '0' is the byte after '/'.
    let sql =
        format!("SELECT {col} FROM {table} WHERE {col} >= ?1 AND {col} < ?2 AND {keep} LIMIT 1");
    let (lo, hi) = (format!("{p}/"), format!("{p}0"));
    conn.query_row(&sql, [lo, hi], |r| r.get(0))
        .optional()
        .map_err(io)
}

/// Keeps the rows of documents whose newest revision is not a deletion.
const LIVE: &str = "deleted = 0 AND rev = \
    (SELECT max(rev) FROM doc_rev AS newest WHERE newest.path = doc_rev.path)";

/// The newest revision of a path, and whether it is a deletion.
struct Head {
    rev: u64,
    deleted: bool,
}

impl Head {
    /// The revision a writer's base must name: none for a deleted document.
    fn live(head: &Option<Head>) -> Option<u64> {
        head.as_ref().filter(|h| !h.deleted).map(|h| h.rev)
    }
}

fn head(conn: &rusqlite::Connection, path: &DocPath) -> Result<Option<Head>, Error> {
    let sql = "SELECT rev, deleted FROM doc_rev WHERE path = ?1 ORDER BY rev DESC LIMIT 1";
    let raw = conn.query_row(sql, [path.as_str()], |r| {
        Ok((r.get::<_, i64>(0)?, r.get::<_, bool>(1)?))
    });
    let raw = raw.optional().map_err(io)?;
    raw.map(|(rev, deleted)| {
        Ok(Head {
            rev: uint(rev)?,
            deleted,
        })
    })
    .transpose()
}

/// Fails unless the live head of `path` is `base`, and answers the head.
fn require_head(
    conn: &rusqlite::Connection,
    path: &DocPath,
    base: Option<RevId>,
) -> Result<Option<Head>, Error> {
    let head = head(conn, path)?;
    let live = Head::live(&head);
    if live == base.map(|b| b.0) {
        return Ok(head);
    }
    Err(Error::Conflict {
        path: path.to_string(),
        base: base.map(|b| b.0),
        head: live,
    })
}

/// A new revision after `head`.
struct Append<'a> {
    path: &'a DocPath,
    body: &'a str,
    deleted: bool,
    /// The other end of a move.
    moved: Option<&'a DocPath>,
}

impl Append<'_> {
    fn insert(
        &self,
        conn: &rusqlite::Connection,
        head: &Option<Head>,
        now: Ts,
    ) -> Result<Rev, Error> {
        let parent = head.as_ref().map(|h| h.rev);
        let id = parent.map_or(1, |h| h + 1);
        let hash = Rev::derived(self.body, now).hash;
        let sql = "INSERT INTO doc_rev (path, rev, parent, hash, at, body, deleted, moved) \
                   VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)";
        conn.execute(
            sql,
            params![
                self.path.as_str(),
                int(id)?,
                parent.map(int).transpose()?,
                hash,
                int(now)?,
                self.body,
                self.deleted,
                self.moved.map(DocPath::as_str),
            ],
        )
        .map_err(io)?;
        Ok(Rev {
            id: RevId(id),
            parent: parent.map(RevId),
            hash,
            at: now,
        })
    }
}

/// Fails if a live document makes `path` both a file and a directory.
fn require_room(conn: &rusqlite::Connection, path: &DocPath) -> Result<(), Error> {
    match conflicting(conn, "doc_rev", "path", path.as_str(), LIVE)? {
        Some(with) => Err(Error::PathConflict {
            path: path.to_string(),
            with,
        }),
        None => Ok(()),
    }
}

/// Big-endian `u32` at `at` in the 100-byte SQLite header.
fn be32(h: &[u8; 100], at: usize) -> u32 {
    u32::from_be_bytes([h[at], h[at + 1], h[at + 2], h[at + 3]])
}

/// The fixed fields of a database file, read without SQLite.
pub(crate) struct Header {
    pub(crate) bytes: [u8; 100],
}

impl Header {
    pub(crate) fn app_id(&self) -> u32 {
        be32(&self.bytes, 68)
    }

    pub(crate) fn user_version(&self) -> u32 {
        be32(&self.bytes, 60)
    }

    pub(crate) fn is_wal(&self) -> bool {
        self.bytes[18] == 2 || self.bytes[19] == 2
    }
}

/// The length and header of the file at `path`, `None` if there is none. The
/// header of an empty file is all zeros.
pub(crate) fn header(path: &Path) -> Result<Option<(u64, Header)>, Error> {
    let mut bytes = [0u8; 100];
    let mut file = match File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(io(e)),
    };
    let len = file.metadata().map_err(io)?.len();
    if len > 0 {
        file.read_exact(&mut bytes).map_err(|_| {
            Error::Io(format!(
                "{}: not a vmd database: not a SQLite file",
                path.display()
            ))
        })?;
    }
    Ok(Some((len, Header { bytes })))
}

/// Decides whether `path` may be opened for writing, touching nothing on disk.
/// An early, cheap refusal; [`SqliteStore::init`] is the authoritative check.
pub(crate) fn vet(path: &Path, schema: &Schema) -> Result<(), Error> {
    let refuse = |why: &str| Error::Io(format!("{}: not a vmd database: {why}", path.display()));
    let header = match header(path)? {
        None | Some((0, _)) => return Ok(()),
        Some((_, header)) => header,
    };
    if &header.bytes[..16] != b"SQLite format 3\0" {
        return Err(refuse("not a SQLite file"));
    }
    let (app_id, version) = (header.app_id(), header.user_version());
    if app_id == schema.app_id && schema.at(version.into()).is_some() {
        return Ok(());
    }
    // Only a SQLite file with no tables at all may be adopted. A WAL-mode file
    // is refused: opening it, even read-only, can create sidecars.
    if app_id != 0 || version != 0 || header.is_wal() {
        return Err(refuse("belongs to another application"));
    }
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let probe = rusqlite::Connection::open_with_flags(path, flags).map_err(io)?;
    let tables: i64 = probe
        .query_row("SELECT count(*) FROM sqlite_master", [], |r| r.get(0))
        .map_err(io)?;
    if tables > 0 {
        return Err(refuse("has tables of its own"));
    }
    Ok(())
}

impl SqliteStore {
    /// Opens (creating and migrating if needed) the database at `path`.
    ///
    /// A file this crate did not create is refused before anything is written
    /// to it (see the module docs). A format 1 database is moved to format 2
    /// (D1110), after a copy of it is written to `<path>.v1.bak`; that is one
    /// way, and older builds refuse the result. An existing `.v1.bak` with
    /// other content is never overwritten: the open fails and nothing changes.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, Error> {
        let path = path.as_ref();
        let conn = connect(path, &DOCS)?;
        Ok(Self {
            conn: init(conn, &DOCS, Some(path))?.into_raw(),
            _lease: None,
        })
    }

    /// Opens the existing database at `path` for reading only. Nothing is
    /// created, initialised or changed; see the module docs for what is refused.
    /// [`DocStore::write`] on the result fails.
    pub fn open_read_only(path: impl AsRef<Path>) -> Result<Self, Error> {
        let conn = read_only::open(path.as_ref(), &DOCS, Mode::Read)?;
        Ok(Self { conn, _lease: None })
    }

    /// Opens the existing database at `path` for reading and writing, without
    /// ever creating, initialising or migrating one. A missing, empty or
    /// foreign file and a store in an older format are refused and left as they
    /// were; see the module docs for the rest. Takes no lease.
    ///
    /// # Errors
    /// [`Error::Io`] saying why the file was not opened.
    pub fn open_existing(path: impl AsRef<Path>) -> Result<Self, Error> {
        let conn = read_only::open(path.as_ref(), &DOCS, Mode::Write)?;
        Ok(Self { conn, _lease: None })
    }

    /// Opens `path` as its single leased writer, or read-only when another
    /// holder has the lease. See [`Access`].
    ///
    /// # Errors
    /// As [`SqliteStore::open`], or [`SqliteStore::open_read_only`] when the
    /// lease is held and the database cannot be read.
    pub fn open_leased(path: impl AsRef<Path>) -> Result<(Self, Access), Error> {
        let path = path.as_ref();
        // Open the resolved path, never `path` again, and check the name still
        // resolves to it once the database exists.
        let (real, lease) = lease::acquire(path)?;
        let Some(lease) = lease else {
            return Ok((Self::open_read_only(&real)?, Access::ReadOnly));
        };
        let mut store = Self::open(&real)?;
        lease::still_the_same(&real)?;
        store._lease = Some(lease);
        Ok((store, Access::Writer))
    }

    /// A private in-memory database; nothing persists.
    pub fn open_in_memory() -> Result<Self, Error> {
        Self::init(Connection::open_in_memory().map_err(io)?)
    }

    /// Verifies ownership on `conn` itself and creates the schema if the
    /// database is new, in one `IMMEDIATE` transaction: initialisation is
    /// serialized across processes, nothing is written unless the database is
    /// verified empty or already ours, and a mismatch fails closed. This binds
    /// the check to the database actually opened, so [`vet`]'s earlier look at
    /// the path cannot be raced.
    fn init(conn: Connection) -> Result<Self, Error> {
        Ok(Self {
            conn: init(conn, &DOCS, None)?.into_raw(),
            _lease: None,
        })
    }

    /// Runs `f` in one read transaction, telling it whether the database has
    /// deletion marks: a format 1 database opened read-only may be moved to
    /// format 2 by another process at any time.
    fn reading<T>(
        &self,
        f: impl FnOnce(&rusqlite::Connection, bool) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let tx = self.conn.unchecked_transaction().map_err(io)?;
        let version: i64 = tx
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .map_err(io)?;
        f(&tx, version >= 2)
    }
}

/// Early-vets `path` against `schema`, then opens it in rollback-journal mode.
pub(crate) fn connect(path: &Path, schema: &Schema) -> Result<Connection, Error> {
    vet(path, schema)?;
    let opts = OpenOptions {
        wal: false,
        ..OpenOptions::default()
    };
    Connection::open_with(path, opts).map_err(io)
}

/// The authoritative ownership check, schema creation and upgrade for `schema`.
/// `path` is the database's file, which an upgrade copies first.
pub(crate) fn init(
    mut conn: Connection,
    schema: &Schema,
    path: Option<&Path>,
) -> Result<Connection, Error> {
    {
        let raw = conn.as_raw_mut();
        // A foreign WAL database must not be checkpointed (and so rewritten) by
        // closing this connection if it is refused.
        raw.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true)
            .map_err(io)?;
        let tx = raw
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(io)?;
        let pragma = |name: &str| {
            tx.pragma_query_value(None, name, |r| r.get::<_, i64>(0))
                .map_err(io)
        };
        let (app_id, version) = (pragma("application_id")?, pragma("user_version")?);
        let found = match app_id == i64::from(schema.app_id) {
            true => schema.at(version),
            false => None,
        };
        if let Some(found) = found {
            check_schema(&tx, found)?;
            if found.version != schema.version {
                if let Some(path) = path {
                    back_up(path, found.version)?;
                }
                (schema.upgrade)(&tx, schema)?;
            }
        } else if app_id == 0 && version == 0 && is_empty(&tx)? {
            for (_, sql) in schema.tables {
                tx.execute_batch(sql).map_err(io)?;
            }
            tx.pragma_update(None, "application_id", schema.app_id)
                .map_err(io)?;
            tx.pragma_update(None, "user_version", schema.version)
                .map_err(io)?;
        } else {
            return Err(Error::Io(
                "not a vmd database: belongs to another application".into(),
            ));
        }
        tx.commit().map_err(io)?;
    }
    Ok(conn)
}

/// Copies the database file to `<path>.v<version>.bak`. The caller holds the
/// write lock and has changed nothing, so the file is the last commit. A copy
/// already there with the same bytes (an earlier, interrupted upgrade) will
/// do; anything else there is left alone and fails the upgrade.
fn back_up(path: &Path, version: u32) -> Result<(), Error> {
    let mut copy = path.as_os_str().to_owned();
    copy.push(format!(".v{version}.bak"));
    let copy = std::path::PathBuf::from(copy);
    let refuse = |why: String| {
        Error::Io(format!(
            "{}: not upgraded: {}: {why}",
            path.display(),
            copy.display()
        ))
    };
    let bytes = std::fs::read(path).map_err(io)?;
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    // The copy holds everything the original does, so it is never more readable
    // than the original, from the moment it exists.
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
        opts.mode(std::fs::metadata(path).map_err(io)?.mode() & 0o777);
    }
    let mut file = match opts.open(&copy) {
        Ok(file) => file,
        Err(e) if e.kind() == ErrorKind::AlreadyExists => {
            return match std::fs::read(&copy) {
                Ok(old) if old == bytes => Ok(()),
                _ => Err(refuse("already exists; move it away".to_owned())),
            };
        }
        Err(e) => return Err(refuse(e.to_string())),
    };
    if let Err(e) = file.write_all(&bytes).and_then(|()| file.sync_all()) {
        drop(file);
        // A partial copy must not pass for a backup, or block the next try.
        let left = std::fs::remove_file(&copy).err();
        return Err(refuse(match left {
            Some(left) => format!("{e}; partial copy left: {left}"),
            None => e.to_string(),
        }));
    }
    Ok(())
}

/// Rebuilds the documents table in the current format, keeping every row. The
/// old table is renamed away first so that the new one's stored text is exactly
/// the schema's.
fn upgrade_docs(tx: &rusqlite::Connection, schema: &Schema) -> Result<(), Error> {
    tx.execute_batch("ALTER TABLE doc_rev RENAME TO doc_rev_old")
        .map_err(io)?;
    for (_, sql) in schema.tables {
        tx.execute_batch(sql).map_err(io)?;
    }
    tx.execute_batch(
        "INSERT INTO doc_rev (path, rev, parent, hash, at, body)
         SELECT path, rev, parent, hash, at, body FROM doc_rev_old;
         DROP TABLE doc_rev_old;",
    )
    .map_err(io)?;
    tx.pragma_update(None, "user_version", schema.version)
        .map_err(io)?;
    check_schema(tx, schema)
}

/// For a format nothing is upgraded to: reaching it is a bug, never a user's file.
pub(crate) fn no_upgrade(_: &rusqlite::Connection, schema: &Schema) -> Result<(), Error> {
    Err(Error::Io(format!(
        "format {} has no earlier format",
        schema.version
    )))
}

/// No tables, views, indexes or triggers.
fn is_empty(conn: &rusqlite::Connection) -> Result<bool, Error> {
    let n: i64 = conn
        .query_row("SELECT count(*) FROM sqlite_master", [], |r| r.get(0))
        .map_err(io)?;
    Ok(n == 0)
}

/// Every table must be exactly the one this crate creates: its stored
/// `CREATE TABLE` text equals the schema's, so columns, types, constraints,
/// collations, keys and `WITHOUT ROWID` all match, and nothing else (other
/// tables, triggers, views) is in the database.
fn check_schema(conn: &rusqlite::Connection, schema: &Schema) -> Result<(), Error> {
    let sql = "SELECT name, sql FROM sqlite_master";
    let mut stmt = conn.prepare(sql).map_err(io)?;
    let rows = stmt.query_map([], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?))
    });
    let objects = rows
        .map_err(io)?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(io)?;
    let table = |n: &str| schema.tables.iter().find(|t| t.0 == n);
    let ours = |(name, sql): &(String, Option<String>)| match table(name) {
        Some((_, want)) => sql.as_deref() == Some(want.trim_end_matches(';')),
        None => {
            sql.is_none()
                && schema
                    .tables
                    .iter()
                    .any(|t| name.starts_with(&format!("sqlite_autoindex_{}_", t.0)))
        }
    };
    let all_present = schema
        .tables
        .iter()
        .all(|t| objects.iter().any(|o| o.0 == t.0));
    if !all_present || !objects.iter().all(ours) {
        return Err(Error::Io("not a vmd database: unexpected schema".into()));
    }
    Ok(())
}

impl DocStore for SqliteStore {
    fn list(&self, prefix: &str) -> Result<Vec<DocPath>, Error> {
        self.reading(|conn, marks| {
            let live = if marks { LIVE } else { "1" };
            let sql = format!(
                "SELECT DISTINCT path FROM doc_rev \
                 WHERE substr(path, 1, length(?1)) = ?1 AND {live} ORDER BY path"
            );
            let mut stmt = conn.prepare(&sql).map_err(io)?;
            let rows = stmt
                .query_map([prefix], |r| r.get::<_, String>(0))
                .map_err(io)?;
            let paths = rows.collect::<rusqlite::Result<Vec<_>>>().map_err(io)?;
            paths.iter().map(|p| DocPath::parse(p)).collect()
        })
    }

    fn read(&self, path: &DocPath, ts: Option<Ts>) -> Result<Document, Error> {
        let at = ts.map_or(i64::MAX, |t| i64::try_from(t).unwrap_or(i64::MAX));
        self.reading(|conn, marks| {
            let deleted = if marks { "deleted" } else { "0" };
            let sql = format!(
                "SELECT {COLS}, {deleted} FROM doc_rev \
                 WHERE path = ?1 AND at <= ?2 ORDER BY rev DESC LIMIT 1"
            );
            let row = conn.query_row(&sql, params![path.as_str(), at], |r| {
                Ok((rev_row(r)?, r.get::<_, bool>(5)?))
            });
            match row.optional().map_err(io)? {
                Some((raw, false)) => document(path, raw),
                _ => Err(Error::NotFound(path.to_string())),
            }
        })
    }

    fn write(
        &mut self,
        path: &DocPath,
        body: &str,
        base: Option<RevId>,
        now: Ts,
    ) -> Result<Rev, Error> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(io)?;
        require_room(&tx, path)?;
        let head = require_head(&tx, path, base)?;
        let append = Append {
            path,
            body,
            deleted: false,
            moved: None,
        };
        let rev = append.insert(&tx, &head, now)?;
        tx.commit().map_err(io)?;
        Ok(rev)
    }

    fn history(&self, path: &DocPath) -> Result<Vec<Rev>, Error> {
        let sql = format!("SELECT {COLS} FROM doc_rev WHERE path = ?1 ORDER BY rev");
        let mut stmt = self.conn.prepare(&sql).map_err(io)?;
        let rows = stmt.query_map([path.as_str()], rev_row).map_err(io)?;
        let raws = rows.collect::<rusqlite::Result<Vec<_>>>().map_err(io)?;
        raws.into_iter()
            .map(|r| document(path, r).map(|d| d.rev))
            .collect()
    }

    fn delete(&mut self, path: &DocPath, base: RevId, now: Ts) -> Result<(), Error> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(io)?;
        if Head::live(&head(&tx, path)?).is_none() {
            return Err(Error::NotFound(path.to_string()));
        }
        let head = require_head(&tx, path, Some(base))?;
        let append = Append {
            path,
            body: "",
            deleted: true,
            moved: None,
        };
        append.insert(&tx, &head, now)?;
        tx.commit().map_err(io)
    }

    fn move_all(&mut self, moves: &[Move], now: Ts) -> Result<Vec<Rev>, Error> {
        Move::check_distinct(moves)?;
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(io)?;
        // Every source goes first, so a move does not stand in its own way. A
        // failure drops the transaction, which undoes all of it.
        let mut bodies = Vec::with_capacity(moves.len());
        for m in moves {
            let head = require_head(&tx, &m.from, Some(m.from_base))?;
            let body: String = tx
                .query_row(
                    "SELECT body FROM doc_rev WHERE path = ?1 AND rev = ?2",
                    params![m.from.as_str(), int(m.from_base.0)?],
                    |r| r.get(0),
                )
                .map_err(io)?;
            let gone = Append {
                path: &m.from,
                body: "",
                deleted: true,
                moved: Some(&m.to),
            };
            gone.insert(&tx, &head, now)?;
            bodies.push(body);
        }
        let mut revs = Vec::with_capacity(moves.len());
        for (m, body) in moves.iter().zip(&bodies) {
            require_room(&tx, &m.to)?;
            let head = require_head(&tx, &m.to, m.to_base)?;
            let arrived = Append {
                path: &m.to,
                body,
                deleted: false,
                moved: Some(&m.from),
            };
            revs.push(arrived.insert(&tx, &head, now)?);
        }
        tx.commit().map_err(io)?;
        Ok(revs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Boundary regression: `init` alone (as if `vet` had been raced or skipped)
    /// must refuse a foreign database and leave it unchanged.
    #[test]
    fn init_refuses_foreign_databases_without_writing() {
        let foreign = [
            "CREATE TABLE t (x);",
            "PRAGMA user_version = 1; CREATE TABLE t (x);",
            "PRAGMA application_id = 7;",
        ];
        for setup in foreign {
            let dir = tempfile::tempdir().unwrap();
            let db = dir.path().join("x.db");
            rusqlite::Connection::open(&db)
                .unwrap()
                .execute_batch(setup)
                .unwrap();
            let before = std::fs::read(&db).unwrap();
            let opts = OpenOptions {
                wal: false,
                ..OpenOptions::default()
            };
            let conn = Connection::open_with(&db, opts).unwrap();
            assert!(SqliteStore::init(conn).is_err(), "{setup}");
            assert_eq!(std::fs::read(&db).unwrap(), before, "{setup}");
            assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1, "{setup}");
        }
    }

    /// Right application id, right version, right column names, but the key,
    /// types or row layout differ: not ours.
    #[test]
    fn init_refuses_owned_looking_schemas() {
        let head = "PRAGMA application_id = 1447904339; PRAGMA user_version = 1;";
        let cols = "path TEXT NOT NULL, rev INTEGER NOT NULL, parent INTEGER, hash TEXT NOT NULL, at INTEGER NOT NULL, body TEXT NOT NULL";
        let tables = [
            format!("CREATE TABLE doc_rev ({cols});"),
            format!("CREATE TABLE doc_rev ({cols}, PRIMARY KEY (path, rev));"),
            format!("CREATE TABLE doc_rev ({cols}, PRIMARY KEY (rev, path)) WITHOUT ROWID;"),
            format!(
                "CREATE TABLE doc_rev ({}, PRIMARY KEY (path, rev)) WITHOUT ROWID;",
                cols.replace("body TEXT NOT NULL", "body BLOB NOT NULL")
            ),
            format!(
                "CREATE TABLE doc_rev ({}, PRIMARY KEY (path, rev)) WITHOUT ROWID;",
                cols.replace("hash TEXT NOT NULL", "hash TEXT")
            ),
        ];
        for table in tables {
            let dir = tempfile::tempdir().unwrap();
            let db = dir.path().join("x.db");
            rusqlite::Connection::open(&db)
                .unwrap()
                .execute_batch(&format!("{head} {table}"))
                .unwrap();
            let before = std::fs::read(&db).unwrap();
            let conn = Connection::open_with(
                &db,
                OpenOptions {
                    wal: false,
                    ..OpenOptions::default()
                },
            )
            .unwrap();
            assert!(SqliteStore::init(conn).is_err(), "{table}");
            assert_eq!(std::fs::read(&db).unwrap(), before, "{table}");
        }
    }

    #[test]
    fn init_accepts_the_schema_it_creates() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("x.db");
        drop(SqliteStore::open(&db).unwrap());
        assert!(SqliteStore::open(&db).is_ok());
    }

    /// A foreign WAL database swapped in after the early check, with committed
    /// but uncheckpointed data: refusing it must not rewrite the main file or
    /// the WAL.
    #[test]
    fn init_refusing_a_foreign_wal_database_rewrites_nothing() {
        let (src, dst) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let db = src.path().join("x.db");
        let live = rusqlite::Connection::open(&db).unwrap();
        live.pragma_update(None, "journal_mode", "WAL").unwrap();
        live.pragma_update(None, "wal_autocheckpoint", 0).unwrap();
        live.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true)
            .unwrap();
        live.execute_batch("CREATE TABLE t (x); INSERT INTO t VALUES (1);")
            .unwrap();
        // Copy while the writer is open: main file plus its uncheckpointed WAL.
        let (db2, wal2) = (dst.path().join("x.db"), dst.path().join("x.db-wal"));
        std::fs::copy(&db, &db2).unwrap();
        std::fs::copy(src.path().join("x.db-wal"), &wal2).unwrap();
        drop(live);
        let (main_before, wal_before) =
            (std::fs::read(&db2).unwrap(), std::fs::read(&wal2).unwrap());
        assert!(!wal_before.is_empty());
        let conn = Connection::open_with(
            &db2,
            OpenOptions {
                wal: false,
                ..OpenOptions::default()
            },
        )
        .unwrap();
        assert!(SqliteStore::init(conn).is_err());
        assert_eq!(std::fs::read(&db2).unwrap(), main_before, "main file");
        assert_eq!(std::fs::read(&wal2).unwrap(), wal_before, "wal");
    }
}

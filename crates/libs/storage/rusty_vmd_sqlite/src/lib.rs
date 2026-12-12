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
//!   `read` at a timestamp returns the newest revision at or before it.
//! - **Atomic writes.** The conflict checks, the compare-and-set and the insert
//!   run in one `IMMEDIATE` transaction, so two writers on one database file
//!   cannot both publish from the same base.
//! - **File/directory rule.** Enforced with indexed lookups (each ancestor, and
//!   the `path/` range), the same rule as [`rusty_vmd::conflicts`].
//!
//! - **Owns its database file.** [`SqliteStore::open`] never writes to a file it
//!   does not own. The header (`application_id`, `user_version`) is read first;
//!   a missing or zero-length file, or an initialised SQLite file with no
//!   tables, is a new store, and anything else must carry this crate's
//!   `application_id` and the expected schema or it is refused. A refused file
//!   is left byte-for-byte unchanged, with no `-wal` or `-shm` sidecar.
//! - **Rollback journal, not WAL.** The journal mode stays `DELETE`, so after
//!   every commit the main file alone is the whole database and its header
//!   stays authoritative for the ownership check.
//! - **Portable copy.** While no write is in flight (the store is idle or
//!   closed), copying the database file is a consistent snapshot; there is no
//!   sidecar to carry along. Otherwise use SQLite's online backup or
//!   `VACUUM INTO`. A restored copy is a *different lineage*: its revision
//!   numbers can diverge from the original's, so drop every open store and
//!   token for the old file and reopen the restored one before writing.
//!
//! Timestamps are stored as `i64`; a `Ts` above `i64::MAX` is refused on write.
//! Documents only: reports stay behind `ReportStore`.

use rusty_sqlite::rusqlite::OpenFlags;
use rusty_sqlite::rusqlite::{self, params, OptionalExtension, Row, TransactionBehavior};
use rusty_sqlite::{Connection, Migrations, OpenOptions};
use rusty_vmd::{DocPath, DocStore, Document, Error, Rev, RevId, Ts};
use std::fs::File;
use std::io::{ErrorKind, Read};
use std::path::Path;

const SCHEMA: &str = "CREATE TABLE doc_rev (
    path   TEXT    NOT NULL,
    rev    INTEGER NOT NULL,
    parent INTEGER,
    hash   TEXT    NOT NULL,
    at     INTEGER NOT NULL,
    body   TEXT    NOT NULL,
    PRIMARY KEY (path, rev)
) WITHOUT ROWID;
PRAGMA application_id = 1447904339;";

/// `application_id` stamped on every database this crate creates ("VMDS").
const APP_ID: u32 = 0x564D_4453;

/// Columns of `doc_rev`, in order; checked when an existing file is opened.
const COLUMNS: [&str; 6] = ["path", "rev", "parent", "hash", "at", "body"];

const COLS: &str = "rev, parent, hash, at, body";

/// A SQLite database as a [`DocStore`].
pub struct SqliteStore {
    conn: Connection,
}

fn io(e: impl std::fmt::Display) -> Error {
    Error::Io(e.to_string())
}

fn int(n: u64) -> Result<i64, Error> {
    i64::try_from(n).map_err(|_| Error::Io(format!("{n} is out of range")))
}

fn uint(n: i64) -> Result<u64, Error> {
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

/// The first existing path that is an ancestor or descendant of `path`.
fn conflicting(conn: &rusqlite::Connection, path: &DocPath) -> Result<Option<String>, Error> {
    let p = path.as_str();
    let ancestors = p.match_indices('/').map(|(i, _)| &p[..i]);
    for a in ancestors {
        let hit = conn.query_row(
            "SELECT path FROM doc_rev WHERE path = ?1 LIMIT 1",
            [a],
            |r| r.get(0),
        );
        if let Some(found) = hit.optional().map_err(io)? {
            return Ok(Some(found));
        }
    }
    // Descendants sort in [`p/`, `p0`): '0' is the byte after '/'.
    let sql = "SELECT path FROM doc_rev WHERE path >= ?1 AND path < ?2 LIMIT 1";
    let (lo, hi) = (format!("{p}/"), format!("{p}0"));
    conn.query_row(sql, [lo, hi], |r| r.get(0))
        .optional()
        .map_err(io)
}

fn head(conn: &rusqlite::Connection, path: &DocPath) -> Result<Option<u64>, Error> {
    let sql = "SELECT max(rev) FROM doc_rev WHERE path = ?1";
    let n: Option<i64> = conn
        .query_row(sql, [path.as_str()], |r| r.get(0))
        .map_err(io)?;
    n.map(uint).transpose()
}

/// Big-endian `u32` at `at` in the 100-byte SQLite header.
fn be32(h: &[u8; 100], at: usize) -> u32 {
    u32::from_be_bytes([h[at], h[at + 1], h[at + 2], h[at + 3]])
}

/// Decides whether `path` may be opened for writing, touching nothing on disk.
/// Returns `true` for a store this crate created, `false` for a new one.
fn vet(path: &Path) -> Result<bool, Error> {
    let refuse = |why: &str| Error::Io(format!("{}: not a vmd database: {why}", path.display()));
    let mut header = [0u8; 100];
    let len = match File::open(path) {
        Ok(mut f) => {
            let len = f.metadata().map_err(io)?.len();
            if len > 0 {
                f.read_exact(&mut header)
                    .map_err(|_| refuse("not a SQLite file"))?;
            }
            len
        }
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(io(e)),
    };
    if len == 0 {
        return Ok(false);
    }
    if &header[..16] != b"SQLite format 3\0" {
        return Err(refuse("not a SQLite file"));
    }
    let (app_id, version) = (be32(&header, 68), be32(&header, 60));
    if app_id == APP_ID && version == 1 {
        return Ok(true);
    }
    // Only a SQLite file with no tables at all may be adopted. A WAL-mode file
    // is refused: opening it, even read-only, can create sidecars.
    let wal = header[18] == 2 || header[19] == 2;
    if app_id != 0 || version != 0 || wal {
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
    Ok(false)
}

impl SqliteStore {
    /// Opens (creating and migrating if needed) the database at `path`.
    ///
    /// A file this crate did not create is refused before anything is written
    /// to it (see the module docs).
    pub fn open(path: impl AsRef<Path>) -> Result<Self, Error> {
        let path = path.as_ref();
        let owned = vet(path)?;
        let opts = OpenOptions {
            wal: false,
            ..OpenOptions::default()
        };
        let store = Self::init(Connection::open_with(path, opts).map_err(io)?)?;
        if owned {
            store.check_schema()?;
        }
        Ok(store)
    }

    /// A private in-memory database; nothing persists.
    pub fn open_in_memory() -> Result<Self, Error> {
        Self::init(Connection::open_in_memory().map_err(io)?)
    }

    /// An existing store must have exactly the columns this crate expects.
    fn check_schema(&self) -> Result<(), Error> {
        let sql = "SELECT name FROM pragma_table_info('doc_rev') ORDER BY cid";
        let mut stmt = self.conn.as_raw().prepare(sql).map_err(io)?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0)).map_err(io)?;
        let cols = rows.collect::<rusqlite::Result<Vec<_>>>().map_err(io)?;
        if cols != COLUMNS {
            return Err(Error::Io(
                "not a vmd database: unexpected doc_rev schema".into(),
            ));
        }
        Ok(())
    }

    fn init(mut conn: Connection) -> Result<Self, Error> {
        conn.migrate(&Migrations::new().add(1, "create doc_rev", SCHEMA))
            .map_err(io)?;
        Ok(Self { conn })
    }
}

impl DocStore for SqliteStore {
    fn list(&self, prefix: &str) -> Result<Vec<DocPath>, Error> {
        let sql = "SELECT DISTINCT path FROM doc_rev WHERE substr(path, 1, length(?1)) = ?1 ORDER BY path";
        let mut stmt = self.conn.as_raw().prepare(sql).map_err(io)?;
        let rows = stmt
            .query_map([prefix], |r| r.get::<_, String>(0))
            .map_err(io)?;
        let paths = rows.collect::<rusqlite::Result<Vec<_>>>().map_err(io)?;
        paths.iter().map(|p| DocPath::parse(p)).collect()
    }

    fn read(&self, path: &DocPath, ts: Option<Ts>) -> Result<Document, Error> {
        let at = ts.map_or(i64::MAX, |t| i64::try_from(t).unwrap_or(i64::MAX));
        let sql = format!(
            "SELECT {COLS} FROM doc_rev WHERE path = ?1 AND at <= ?2 ORDER BY rev DESC LIMIT 1"
        );
        let raw = self
            .conn
            .as_raw()
            .query_row(&sql, params![path.as_str(), at], rev_row);
        let raw = raw.optional().map_err(io)?;
        document(path, raw.ok_or_else(|| Error::NotFound(path.to_string()))?)
    }

    fn write(
        &mut self,
        path: &DocPath,
        body: &str,
        base: Option<RevId>,
        now: Ts,
    ) -> Result<Rev, Error> {
        let at = int(now)?;
        let tx = self
            .conn
            .as_raw_mut()
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(io)?;
        if let Some(with) = conflicting(&tx, path)? {
            return Err(Error::PathConflict {
                path: path.to_string(),
                with,
            });
        }
        let head = head(&tx, path)?;
        if head != base.map(|b| b.0) {
            let (base, head) = (base.map(|b| b.0), head);
            return Err(Error::Conflict {
                path: path.to_string(),
                base,
                head,
            });
        }
        let id = head.map_or(1, |h| h + 1);
        let hash = Rev::derived(body, now).hash;
        let sql = format!(
            "INSERT INTO doc_rev (path, {}) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            "rev, parent, hash, at, body"
        );
        let parent = head.map(int).transpose()?;
        tx.execute(
            &sql,
            params![path.as_str(), int(id)?, parent, hash, at, body],
        )
        .map_err(io)?;
        tx.commit().map_err(io)?;
        Ok(Rev {
            id: RevId(id),
            parent: head.map(RevId),
            hash,
            at: now,
        })
    }

    fn history(&self, path: &DocPath) -> Result<Vec<Rev>, Error> {
        let sql = format!("SELECT {COLS} FROM doc_rev WHERE path = ?1 ORDER BY rev");
        let mut stmt = self.conn.as_raw().prepare(&sql).map_err(io)?;
        let rows = stmt.query_map([path.as_str()], rev_row).map_err(io)?;
        let raws = rows.collect::<rusqlite::Result<Vec<_>>>().map_err(io)?;
        raws.into_iter()
            .map(|r| document(path, r).map(|d| d.rev))
            .collect()
    }
}

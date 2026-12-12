//! SQLite [`DocStore`] adapter for `rusty_vmd`.
//!
//! The restart-durable store the files adapter's design calls for.
//!
//! - **Durable, non-reusing revisions.** Each path has a monotonic revision
//!   counter stored with its rows, so a token from before A -> B -> A, or from
//!   before a restart, is stale ([`Error::Conflict`]), the same as `MemStore`.
//! - **Full history.** Every write appends a row; nothing is overwritten.
//!   `read` at a timestamp returns the newest revision at or before it.
//! - **Atomic writes.** The conflict checks, the compare-and-set and the insert
//!   run in one `IMMEDIATE` transaction, so two writers on one database file
//!   cannot both publish from the same base.
//! - **File/directory rule.** Enforced with indexed lookups (each ancestor, and
//!   the `path/` range), the same rule as [`rusty_vmd::conflicts`].
//!
//! Timestamps are stored as `i64`; a `Ts` above `i64::MAX` is refused on write.
//! Documents only: reports stay behind `ReportStore`.

use rusty_sqlite::rusqlite::{self, params, OptionalExtension, Row, TransactionBehavior};
use rusty_sqlite::{Connection, Migrations};
use rusty_vmd::{DocPath, DocStore, Document, Error, Rev, RevId, Ts};
use std::path::Path;

const SCHEMA: &str = "CREATE TABLE doc_rev (
    path   TEXT    NOT NULL,
    rev    INTEGER NOT NULL,
    parent INTEGER,
    hash   TEXT    NOT NULL,
    at     INTEGER NOT NULL,
    body   TEXT    NOT NULL,
    PRIMARY KEY (path, rev)
) WITHOUT ROWID;";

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

impl SqliteStore {
    /// Opens (creating and migrating if needed) the database at `path`.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, Error> {
        Self::init(Connection::open(path).map_err(io)?)
    }

    /// A private in-memory database; nothing persists.
    pub fn open_in_memory() -> Result<Self, Error> {
        Self::init(Connection::open_in_memory().map_err(io)?)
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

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

mod read_only;
mod reports;

pub use reports::SqliteReports;

use rusty_sqlite::rusqlite::config::DbConfig;
use rusty_sqlite::rusqlite::OpenFlags;
use rusty_sqlite::rusqlite::{self, params, OptionalExtension, Row, TransactionBehavior};
use rusty_sqlite::{Connection, OpenOptions};
use rusty_vmd::{DocPath, DocStore, Document, Error, Rev, RevId, Ts};
use std::fs::File;
use std::io::{ErrorKind, Read};
use std::path::Path;

/// What a database this crate owns looks like: its `application_id` and the
/// exact `CREATE TABLE` text of every table (name, SQL). `user_version` is 1.
pub(crate) struct Schema {
    pub(crate) app_id: u32,
    pub(crate) tables: &'static [(&'static str, &'static str)],
}

const DOCS: Schema = Schema {
    app_id: 0x564D_4453, // "VMDS"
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
/// descendant of `p`. `table` and `col` are this crate's own constants.
pub(crate) fn conflicting(
    conn: &rusqlite::Connection,
    table: &str,
    col: &str,
    p: &str,
) -> Result<Option<String>, Error> {
    let ancestors = p.match_indices('/').map(|(i, _)| &p[..i]);
    for a in ancestors {
        let hit = conn.query_row(
            &format!("SELECT {col} FROM {table} WHERE {col} = ?1 LIMIT 1"),
            [a],
            |r| r.get(0),
        );
        if let Some(found) = hit.optional().map_err(io)? {
            return Ok(Some(found));
        }
    }
    // Descendants sort in [`p/`, `p0`): '0' is the byte after '/'.
    let sql = format!("SELECT {col} FROM {table} WHERE {col} >= ?1 AND {col} < ?2 LIMIT 1");
    let (lo, hi) = (format!("{p}/"), format!("{p}0"));
    conn.query_row(&sql, [lo, hi], |r| r.get(0))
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
    if app_id == schema.app_id && version == 1 {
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
    /// to it (see the module docs).
    pub fn open(path: impl AsRef<Path>) -> Result<Self, Error> {
        let path = path.as_ref();
        Self::init(connect(path, &DOCS)?)
    }

    /// Opens the existing database at `path` for reading only. Nothing is
    /// created, initialised or changed; see the module docs for what is refused.
    /// [`DocStore::write`] on the result fails.
    pub fn open_read_only(path: impl AsRef<Path>) -> Result<Self, Error> {
        let conn = read_only::open(path.as_ref(), &DOCS)?;
        Ok(Self { conn })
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
            conn: init(conn, &DOCS)?.into_raw(),
        })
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

/// The authoritative ownership check and schema creation for `schema`.
pub(crate) fn init(mut conn: Connection, schema: &Schema) -> Result<Connection, Error> {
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
        if app_id == i64::from(schema.app_id) && version == 1 {
            check_schema(&tx, schema)?;
        } else if app_id == 0 && version == 0 && is_empty(&tx)? {
            for (_, sql) in schema.tables {
                tx.execute_batch(sql).map_err(io)?;
            }
            tx.pragma_update(None, "application_id", schema.app_id)
                .map_err(io)?;
            tx.pragma_update(None, "user_version", 1).map_err(io)?;
        } else {
            return Err(Error::Io(
                "not a vmd database: belongs to another application".into(),
            ));
        }
        tx.commit().map_err(io)?;
    }
    Ok(conn)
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
        let sql = "SELECT DISTINCT path FROM doc_rev WHERE substr(path, 1, length(?1)) = ?1 ORDER BY path";
        let mut stmt = self.conn.prepare(sql).map_err(io)?;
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
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(io)?;
        if let Some(with) = conflicting(&tx, "doc_rev", "path", path.as_str())? {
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
        let mut stmt = self.conn.prepare(&sql).map_err(io)?;
        let rows = stmt.query_map([path.as_str()], rev_row).map_err(io)?;
        let raws = rows.collect::<rusqlite::Result<Vec<_>>>().map_err(io)?;
        raws.into_iter()
            .map(|r| document(path, r).map(|d| d.rev))
            .collect()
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

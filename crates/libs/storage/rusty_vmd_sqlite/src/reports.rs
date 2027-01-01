//! SQLite [`ReportStore`]: report definitions and pushed snapshots that survive a restart.

use crate::read_only::Mode;
use crate::{
    check_schema, conflicting, connect, init, int, io, no_upgrade, read_only, uint, Schema,
};
use rusty_json::{Map, Value};
use rusty_sqlite::rusqlite::{self, params, OptionalExtension, TransactionBehavior};
use rusty_sqlite::Connection;
use rusty_vmd::{
    check_read_path, Error, Query, ReadCount, ReadLog, Report, ReportPath, ReportStore, Snapshot,
    Ts, ViewDef,
};
use std::collections::BTreeMap;
use std::path::Path;

/// The reports format before read telemetry.
const REPORTS_V1: Schema = Schema {
    app_id: 0x564D_4452, // "VMDR"
    version: 1,
    older: None,
    upgrade: no_upgrade,
    tables: &[
        (
            "report",
            "CREATE TABLE report (
    path TEXT NOT NULL PRIMARY KEY,
    def  TEXT NOT NULL
) WITHOUT ROWID;",
        ),
        (
            "snapshot",
            "CREATE TABLE snapshot (
    key  TEXT    NOT NULL PRIMARY KEY,
    at   INTEGER NOT NULL,
    rows TEXT    NOT NULL
) WITHOUT ROWID;",
        ),
    ],
};

const READ_COUNT: (&str, &str) = (
    "read_count",
    "CREATE TABLE read_count (
    path    TEXT    NOT NULL PRIMARY KEY,
    reads   INTEGER NOT NULL,
    last_at INTEGER NOT NULL
) WITHOUT ROWID;",
);

const REPORTS: Schema = Schema {
    app_id: 0x564D_4452, // "VMDR"
    version: 2,
    older: Some(&REPORTS_V1),
    upgrade: upgrade_reports,
    tables: &[REPORTS_V1.tables[0], REPORTS_V1.tables[1], READ_COUNT],
};

/// Format 1 to 2 adds the read-count table; nothing else changes.
fn upgrade_reports(tx: &rusqlite::Connection, schema: &Schema) -> Result<(), Error> {
    tx.execute_batch(READ_COUNT.1).map_err(io)?;
    tx.pragma_update(None, "user_version", schema.version)
        .map_err(io)?;
    check_schema(tx, schema)
}

/// A SQLite database as a [`ReportStore`]. Owns its file under the same rules as
/// [`crate::SqliteStore`]: a foreign file is refused unchanged; the journal is rollback mode.
pub struct SqliteReports {
    conn: rusqlite::Connection,
}

impl SqliteReports {
    /// Opens (creating if needed) the report database at `path`.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, Error> {
        let conn = init(
            connect(path.as_ref(), &REPORTS)?,
            &REPORTS,
            Some(path.as_ref()),
        )?
        .into_raw();
        Ok(Self { conn })
    }

    /// A private in-memory database; nothing persists.
    pub fn open_in_memory() -> Result<Self, Error> {
        let conn = init(Connection::open_in_memory().map_err(io)?, &REPORTS, None)?.into_raw();
        Ok(Self { conn })
    }

    /// Opens the existing report database at `path` for reading only, under the
    /// same rules as [`crate::SqliteStore::open_read_only`].
    pub fn open_read_only(path: impl AsRef<Path>) -> Result<Self, Error> {
        let conn = read_only::open(path.as_ref(), &REPORTS, Mode::Read)?;
        Ok(Self { conn })
    }
}

fn corrupt(what: &str) -> Error {
    Error::Io(format!("corrupt row: {what}"))
}

fn text(v: Option<&Value>, what: &str) -> Result<String, Error> {
    v.and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| corrupt(what))
}

fn strings(v: Option<&Value>, what: &str) -> Result<BTreeMap<String, String>, Error> {
    let obj = v.and_then(Value::as_object).ok_or_else(|| corrupt(what))?;
    let item = |(k, v): (&String, &Value)| Ok((k.clone(), text(Some(v), what)?));
    obj.iter().map(item).collect()
}

fn encode(def: &ViewDef) -> String {
    let obj = |m: &BTreeMap<String, String>| {
        let mut o = Map::new();
        for (k, v) in m {
            o.insert(k.clone(), Value::from(v.as_str()));
        }
        Value::Object(o)
    };
    let mut queries = Map::new();
    for (name, q) in &def.queries {
        let mut o = Map::new();
        o.insert("source".into(), Value::from(q.source.as_str()));
        o.insert("op".into(), Value::from(q.op.as_str()));
        o.insert("args".into(), q.args.clone());
        queries.insert(name.clone(), Value::Object(o));
    }
    let mut root = Map::new();
    root.insert("template".into(), Value::from(def.template.as_str()));
    root.insert("vars".into(), obj(&def.vars));
    root.insert("queries".into(), Value::Object(queries));
    Value::Object(root).to_json_string()
}

fn decode(s: &str) -> Result<ViewDef, Error> {
    let root = Value::parse(s).map_err(|_| corrupt("report definition is not JSON"))?;
    let query = |v: &Value| {
        Ok(Query {
            source: text(v.get("source"), "query source")?,
            op: text(v.get("op"), "query op")?,
            args: v
                .get("args")
                .cloned()
                .ok_or_else(|| corrupt("query args"))?,
        })
    };
    let queries = root
        .get("queries")
        .and_then(Value::as_object)
        .ok_or_else(|| corrupt("queries"))?;
    Ok(ViewDef {
        template: text(root.get("template"), "template")?,
        vars: strings(root.get("vars"), "vars")?,
        queries: queries
            .iter()
            .map(|(k, v)| Ok((k.clone(), query(v)?)))
            .collect::<Result<_, Error>>()?,
    })
}

fn path_of(s: &str) -> Result<ReportPath, Error> {
    ReportPath::parse(s).map_err(|_| corrupt("report path"))
}

impl ReportStore for SqliteReports {
    fn put_report(&mut self, report: Report) -> Result<(), Error> {
        let path = report.path.as_str();
        // Refuse what could not be read back (e.g. args at the JSON nesting limit).
        let def = encode(&report.def);
        decode(&def).map_err(|_| Error::Io(format!("{path}: definition cannot be stored")))?;
        let tx = (self.conn)
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(io)?;
        if let Some(with) = conflicting(&tx, "report", "path", path, "1")? {
            return Err(Error::PathConflict {
                path: path.to_owned(),
                with,
            });
        }
        let sql = "INSERT INTO report (path, def) VALUES (?1, ?2)
                   ON CONFLICT (path) DO UPDATE SET def = excluded.def";
        tx.execute(sql, params![path, def]).map_err(io)?;
        tx.commit().map_err(io)
    }

    fn report(&self, path: &ReportPath) -> Result<Option<Report>, Error> {
        let sql = "SELECT def FROM report WHERE path = ?1";
        let def: Option<String> = (self.conn)
            .query_row(sql, [path.as_str()], |r| r.get(0))
            .optional()
            .map_err(io)?;
        let make = |d: String| {
            decode(&d).map(|def| Report {
                path: path.clone(),
                def,
            })
        };
        def.map(make).transpose()
    }

    fn remove_reports(&mut self, paths: &[ReportPath]) -> Result<usize, Error> {
        let tx = (self.conn)
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(io)?;
        let mut removed = 0;
        for path in paths {
            let sql = "DELETE FROM report WHERE path = ?1";
            removed += tx.execute(sql, [path.as_str()]).map_err(io)?;
        }
        tx.commit().map_err(io)?;
        Ok(removed)
    }

    fn reports(&self) -> Result<Vec<ReportPath>, Error> {
        let mut stmt = (self.conn)
            .prepare("SELECT path FROM report ORDER BY path")
            .map_err(io)?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0)).map_err(io)?;
        let paths = rows.collect::<Result<Vec<_>, _>>().map_err(io)?;
        paths.iter().map(|p| path_of(p)).collect()
    }

    fn snapshot(&self, key: &str) -> Result<Option<Snapshot>, Error> {
        let sql = "SELECT at, rows FROM snapshot WHERE key = ?1";
        let raw: Option<(i64, String)> = (self.conn)
            .query_row(sql, [key], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()
            .map_err(io)?;
        let make = |(at, rows): (i64, String)| {
            let rows = Value::parse(&rows).map_err(|_| corrupt("snapshot rows are not JSON"))?;
            let rows = rows
                .as_array()
                .cloned()
                .ok_or_else(|| corrupt("snapshot rows"))?;
            Ok(Snapshot {
                at: uint(at)?,
                rows,
            })
        };
        raw.map(make).transpose()
    }

    fn put_snapshot(&mut self, key: &str, snap: Snapshot) -> Result<(), Error> {
        let rows = Value::Array(snap.rows).to_json_string();
        Value::parse(&rows).map_err(|_| Error::Io(format!("{key}: rows cannot be stored")))?;
        let sql = "INSERT INTO snapshot (key, at, rows) VALUES (?1, ?2, ?3)
                   ON CONFLICT (key) DO UPDATE SET at = excluded.at, rows = excluded.rows";
        (self.conn)
            .execute(sql, params![key, int(snap.at)?, rows])
            .map(drop)
            .map_err(io)
    }
}

impl ReadLog for SqliteReports {
    /// A count stops at `i64::MAX` (saturates) rather than overflowing.
    fn record_read(&mut self, path: &str, now: Ts) -> Result<(), Error> {
        check_read_path(path)?;
        let sql = "INSERT INTO read_count (path, reads, last_at) VALUES (?1, 1, ?2)
                   ON CONFLICT (path) DO UPDATE SET
                   reads = CASE WHEN reads < 9223372036854775807 THEN reads + 1 ELSE reads END,
                   last_at = MAX(last_at, excluded.last_at)";
        (self.conn)
            .execute(sql, params![path, int(now)?])
            .map(drop)
            .map_err(io)
    }

    fn read_counts(&self) -> Result<Vec<ReadCount>, Error> {
        let sql = "SELECT path, reads, last_at FROM read_count ORDER BY path";
        let mut stmt = (self.conn).prepare(sql).map_err(io)?;
        let rows = stmt
            .query_map([], |r| {
                Ok((r.get::<_, String>(0)?, r.get(1)?, r.get::<_, i64>(2)?))
            })
            .map_err(io)?;
        let raw = rows.collect::<Result<Vec<_>, _>>().map_err(io)?;
        raw.into_iter()
            .map(|(path, reads, at)| {
                Ok(ReadCount {
                    path,
                    reads: uint(reads)?,
                    last_at: uint(at)?,
                })
            })
            .collect()
    }
}

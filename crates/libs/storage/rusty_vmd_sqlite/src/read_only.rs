//! Opening an existing database, never creating, initialising or migrating it.

use crate::{check_schema, header, io, Schema};
use rusty_sqlite::rusqlite::config::DbConfig;
use rusty_sqlite::rusqlite::{Connection, OpenFlags};
use rusty_sqlite::OpenOptions;
use rusty_vmd::Error;
use std::ffi::OsString;
use std::path::Path;

/// What the connection may do.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    /// Read the current format or an older one.
    Read,
    /// Read and write the current format only: writing an older one would mean
    /// upgrading it.
    Write,
}

impl Mode {
    /// The format of a database of this crate at `version`, if this mode takes it.
    fn takes(self, schema: &Schema, version: i64) -> Result<&Schema, &'static str> {
        match schema.at(version) {
            None => Err("not an initialised vmd database of this kind"),
            Some(found) if self == Self::Write && found.version != schema.version => {
                Err("it is in an older format, which this open does not upgrade")
            }
            Some(found) => Ok(found),
        }
    }
}

/// Opens the database at `path`, refusing anything that is not already a
/// complete database of `schema` in a format `mode` takes.
///
/// Nothing is created, initialised or migrated. The header is checked before
/// SQLite opens the file, so a refused file has had nothing but a read.
pub(crate) fn open(path: &Path, schema: &Schema, mode: Mode) -> Result<Connection, Error> {
    let refuse = |why: &str| Error::Io(format!("{}: not opened: {why}", path.display()));
    let header = match header(path)? {
        None => return Err(refuse("no such file")),
        Some((0, _)) => return Err(refuse("the file is empty")),
        Some((_, header)) => header,
    };
    if &header.bytes[..16] != b"SQLite format 3\0" {
        return Err(refuse("not a SQLite file"));
    }
    if header.app_id() != schema.app_id {
        return Err(refuse("not an initialised vmd database of this kind"));
    }
    mode.takes(schema, header.user_version().into())
        .map_err(refuse)?;
    // Reading a WAL database can create or rewrite its sidecar files, and SQLite
    // takes a stray `-wal` as a reason to switch to it. The store never uses WAL.
    let mut wal = OsString::from(path);
    wal.push("-wal");
    if header.is_wal() || Path::new(&wal).exists() {
        return Err(refuse("it is in WAL mode or has a -wal file"));
    }
    // No `SQLITE_OPEN_URI`: the path is a file name and nothing else.
    let access = match mode {
        Mode::Read => OpenFlags::SQLITE_OPEN_READ_ONLY,
        // Without `SQLITE_OPEN_CREATE`: a file gone since the check stays gone.
        Mode::Write => OpenFlags::SQLITE_OPEN_READ_WRITE,
    };
    let flags = access | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let conn = Connection::open_with_flags(path, flags).map_err(io)?;
    conn.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true)
        .map_err(io)?;
    conn.busy_timeout(OpenOptions::default().busy_timeout)
        .map_err(io)?;
    validate(&conn, schema, mode)?;
    Ok(conn)
}

/// The authoritative identity check, on the opened connection. The header check
/// above is only an early refusal: another connection may have changed the
/// format since. One read transaction, so the two pragmas and the tables are
/// read from the same commit.
fn validate(conn: &Connection, schema: &Schema, mode: Mode) -> Result<(), Error> {
    let tx = conn.unchecked_transaction().map_err(io)?;
    let pragma = |name: &str| {
        tx.pragma_query_value(None, name, |r| r.get::<_, i64>(0))
            .map_err(io)
    };
    let found = match pragma("application_id")? == i64::from(schema.app_id) {
        true => mode.takes(schema, pragma("user_version")?),
        false => Err("not an initialised vmd database of this kind"),
    };
    let found = found.map_err(|why| Error::Io(format!("not opened: {why}")))?;
    check_schema(&tx, found)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCHEMA: Schema = Schema {
        app_id: 42,
        version: 1,
        older: None,
        upgrade: crate::no_upgrade,
        tables: &[("t", "CREATE TABLE t (x);")],
    };

    /// The format may change between the header read and the open, so the
    /// opened connection is checked for it too.
    #[test]
    fn the_opened_connection_is_checked_for_the_format_identity() {
        let cases = [
            ("PRAGMA application_id = 42; PRAGMA user_version = 1;", true),
            (
                "PRAGMA application_id = 42; PRAGMA user_version = 2;",
                false,
            ),
            ("PRAGMA application_id = 7; PRAGMA user_version = 1;", false),
        ];
        for (pragmas, accepted) in cases {
            let conn = Connection::open_in_memory().unwrap();
            conn.execute_batch("CREATE TABLE t (x);").unwrap();
            conn.execute_batch(pragmas).unwrap();
            assert_eq!(
                validate(&conn, &SCHEMA, Mode::Read).is_ok(),
                accepted,
                "{pragmas}"
            );
        }
    }
}

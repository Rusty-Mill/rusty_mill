//! Read telemetry (card #1963): paths and counts only, in the reports database.

use rusty_sqlite::rusqlite::Connection;
use rusty_vmd::{DocPath, Error, MemReadLog, MemStore, ReadCount, ReadLog, Vmd};
use rusty_vmd_sqlite::SqliteReports;

fn count(path: &str, reads: u64, last_at: u64) -> ReadCount {
    ReadCount {
        path: path.into(),
        reads,
        last_at,
    }
}

/// Behaviour every `ReadLog` must share: `MemReadLog` is the reference.
fn conforms(log: &mut dyn ReadLog) {
    assert!(log.read_counts().unwrap().is_empty());
    log.record_read("notes/b.md", 10).unwrap();
    log.record_read("notes/a.md", 20).unwrap();
    log.record_read("notes/b.md", 30).unwrap();
    log.record_read("reports/r.md", 5).unwrap();
    log.record_read("notes/b.md", 7).unwrap(); // late clock: last_at never goes back
    assert_eq!(
        log.read_counts().unwrap(),
        [
            count("notes/a.md", 1, 20),
            count("notes/b.md", 3, 30),
            count("reports/r.md", 1, 5),
        ]
    );
    for bad in ["", "../x", "a//b", "reports", "a\0b"] {
        assert!(log.record_read(bad, 1).is_err(), "{bad:?}");
    }
    assert_eq!(log.read_counts().unwrap().len(), 3);
}

#[test]
fn mem_log_conforms() {
    conforms(&mut MemReadLog::default());
}

#[test]
fn sqlite_log_conforms() {
    conforms(&mut SqliteReports::open_in_memory().unwrap());
}

#[test]
fn counts_survive_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("reports.db");
    SqliteReports::open(&db)
        .unwrap()
        .record_read("a.md", 1)
        .unwrap();
    let mut again = SqliteReports::open(&db).unwrap();
    again.record_read("a.md", 2).unwrap();
    assert_eq!(again.read_counts().unwrap(), [count("a.md", 2, 2)]);
}

#[test]
fn a_format_1_database_gains_the_table_and_a_backup() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("reports.db");
    let v1 = "PRAGMA application_id = 1447904338; PRAGMA user_version = 1;
        CREATE TABLE report (
    path TEXT NOT NULL PRIMARY KEY,
    def  TEXT NOT NULL
) WITHOUT ROWID;
        CREATE TABLE snapshot (
    key  TEXT    NOT NULL PRIMARY KEY,
    at   INTEGER NOT NULL,
    rows TEXT    NOT NULL
) WITHOUT ROWID;
        INSERT INTO snapshot VALUES ('k', 9, '[]');";
    Connection::open(&db).unwrap().execute_batch(v1).unwrap();
    let mut s = SqliteReports::open(&db).unwrap();
    s.record_read("a.md", 3).unwrap();
    assert_eq!(s.read_counts().unwrap(), [count("a.md", 1, 3)]);
    assert_eq!(
        rusty_vmd::ReportStore::snapshot(&s, "k")
            .unwrap()
            .unwrap()
            .at,
        9
    );
    assert!(dir.path().join("reports.db.v1.bak").exists());
}

#[test]
fn the_table_holds_no_content_columns() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("reports.db");
    SqliteReports::open(&db).unwrap();
    let conn = Connection::open(&db).unwrap();
    let cols: Vec<String> = conn
        .prepare("SELECT name FROM pragma_table_info('read_count')")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(cols, ["path", "reads", "last_at"]);
}

#[test]
fn open_logged_counts_successful_reads_only() {
    let mut vmd = Vmd::new(MemStore::new(), MemStore::new());
    let path = DocPath::parse("n/a.md").unwrap();
    vmd.write(&path, "secret body", None, 1).unwrap();
    let mut log = MemReadLog::default();

    let (body, logged) = vmd.open_logged("n/a.md", &mut log, 5).unwrap();
    assert_eq!(body, "secret body");
    logged.unwrap();
    assert!(matches!(
        vmd.open_logged("n/missing.md", &mut log, 6),
        Err(Error::NotFound(_))
    ));
    assert_eq!(log.read_counts().unwrap(), [count("n/a.md", 1, 5)]);
}

struct Broken;
impl ReadLog for Broken {
    fn record_read(&mut self, _: &str, _: u64) -> Result<(), Error> {
        Err(Error::Io("disk full".into()))
    }
    fn read_counts(&self) -> Result<Vec<ReadCount>, Error> {
        Ok(vec![])
    }
}

#[test]
fn a_failing_log_does_not_lose_the_body() {
    let mut vmd = Vmd::new(MemStore::new(), MemStore::new());
    vmd.write(&DocPath::parse("a.md").unwrap(), "x", None, 1)
        .unwrap();
    let (body, logged) = vmd.open_logged("a.md", &mut Broken, 2).unwrap();
    assert_eq!(body, "x");
    assert!(matches!(logged, Err(Error::Io(_))));
}

#[test]
fn a_count_at_the_maximum_saturates_and_stays_readable() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("reports.db");
    SqliteReports::open(&db).unwrap();
    let conn = Connection::open(&db).unwrap();
    conn.execute(
        "INSERT INTO read_count VALUES ('a.md', ?1, 1)",
        [i64::MAX - 1],
    )
    .unwrap();
    drop(conn);
    let mut s = SqliteReports::open(&db).unwrap();
    s.record_read("a.md", 2).unwrap();
    s.record_read("a.md", 3).unwrap();
    assert_eq!(
        s.read_counts().unwrap(),
        [count("a.md", i64::MAX as u64, 3)]
    );
}

#[cfg(unix)]
#[test]
fn the_backup_is_no_more_readable_than_the_original() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("reports.db");
    let v1 = "PRAGMA application_id = 1447904338; PRAGMA user_version = 1;
        CREATE TABLE report (
    path TEXT NOT NULL PRIMARY KEY,
    def  TEXT NOT NULL
) WITHOUT ROWID;
        CREATE TABLE snapshot (
    key  TEXT    NOT NULL PRIMARY KEY,
    at   INTEGER NOT NULL,
    rows TEXT    NOT NULL
) WITHOUT ROWID;";
    Connection::open(&db).unwrap().execute_batch(v1).unwrap();
    std::fs::set_permissions(&db, std::fs::Permissions::from_mode(0o600)).unwrap();
    SqliteReports::open(&db).unwrap();
    let bak = std::fs::metadata(dir.path().join("reports.db.v1.bak")).unwrap();
    assert_eq!(bak.permissions().mode() & 0o777, 0o600);
}

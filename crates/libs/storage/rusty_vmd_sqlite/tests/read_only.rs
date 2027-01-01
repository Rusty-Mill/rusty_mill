//! The read-only open: what it refuses is left byte for byte, and what it
//! accepts is only read. Every file here is a disposable one.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use rusty_json::Value;
use rusty_sqlite::rusqlite::Connection as Raw;
use rusty_vmd::{
    DocPath, DocStore, Error, Query, Report, ReportPath, ReportStore, Snapshot, ViewDef,
};
use rusty_vmd_sqlite::{SqliteReports, SqliteStore};
use tempfile::TempDir;

/// Every file in `dir` with its bytes: equal snapshots mean nothing was
/// written, created or removed.
fn files(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    fs::read_dir(dir)
        .expect("list")
        .map(|entry| {
            let entry = entry.expect("entry");
            let name = entry.file_name().to_string_lossy().into_owned();
            let bytes = if entry.path().is_file() {
                fs::read(entry.path()).expect("read")
            } else {
                Vec::new()
            };
            (name, bytes)
        })
        .collect()
}

fn path(p: &str) -> DocPath {
    DocPath::parse(p).expect("test path")
}

/// A document database holding one document, closed.
fn documents(dir: &Path) -> PathBuf {
    let db = dir.join("docs.db");
    let mut store = SqliteStore::open(&db).expect("create");
    store
        .write(&path("a.md"), "first", None, 1_000)
        .expect("write");
    db
}

fn query() -> Query {
    Query {
        source: "s".into(),
        op: "o".into(),
        args: Value::from("x"),
    }
}

fn report_path() -> ReportPath {
    ReportPath::parse("reports/r.md").expect("report path")
}

fn report() -> Report {
    Report {
        path: report_path(),
        def: ViewDef {
            template: "t".into(),
            vars: BTreeMap::new(),
            queries: BTreeMap::from([("q".to_owned(), query())]),
        },
    }
}

/// A report database holding one report and its snapshot, closed.
fn reports(dir: &Path) -> PathBuf {
    let db = dir.join("reports.db");
    let mut store = SqliteReports::open(&db).expect("create");
    store.put_report(report()).expect("report");
    let snap = Snapshot {
        at: 5,
        rows: Vec::new(),
    };
    store.put_snapshot(&query().key(), snap).expect("snapshot");
    db
}

/// Both read-only opens refuse `target` and leave its directory as it was.
fn refused_untouched(dir: &Path, target: &Path, case: &str) {
    let before = files(dir);
    assert!(SqliteStore::open_read_only(target).is_err(), "{case}");
    assert!(SqliteReports::open_read_only(target).is_err(), "{case}");
    assert_eq!(files(dir), before, "{case}");
}

fn sql(db: &Path, statements: &str) {
    Raw::open(db)
        .expect("open")
        .execute_batch(statements)
        .expect("statements");
}

#[test]
fn a_missing_file_is_refused_and_not_created() {
    let dir = TempDir::new().expect("temp dir");
    refused_untouched(dir.path(), &dir.path().join("none.db"), "missing");
    assert!(files(dir.path()).is_empty());
}

#[test]
fn empty_and_invalid_files_are_refused_and_unchanged() {
    let cases: [(&str, &[u8]); 3] = [
        ("empty", b""),
        ("shorter than a header", b"SQLite format 3\0"),
        ("not a database", &[b'x'; 4096]),
    ];
    for (case, bytes) in cases {
        let dir = TempDir::new().expect("temp dir");
        let db = dir.path().join("x.db");
        fs::write(&db, bytes).expect("write");
        refused_untouched(dir.path(), &db, case);
    }
    let dir = TempDir::new().expect("temp dir");
    refused_untouched(dir.path(), dir.path(), "a directory");
}

#[test]
fn uninitialised_and_unsupported_databases_are_refused_and_unchanged() {
    let cases = [
        // A valid SQLite file that `open` would adopt and initialise.
        ("no tables", "PRAGMA user_version = 0; VACUUM;"),
        ("another application", "CREATE TABLE t (x);"),
        (
            "our id, no schema",
            "PRAGMA application_id = 1447904339; PRAGMA user_version = 1;",
        ),
        (
            "our id, foreign schema",
            "PRAGMA application_id = 1447904339; PRAGMA user_version = 1; CREATE TABLE t (x);",
        ),
    ];
    for (case, statements) in cases {
        let dir = TempDir::new().expect("temp dir");
        let db = dir.path().join("x.db");
        sql(&db, statements);
        assert!(!fs::read(&db).expect("read").is_empty(), "{case}");
        refused_untouched(dir.path(), &db, case);
    }
}

#[test]
fn a_newer_version_or_the_other_kind_of_store_is_refused_and_unchanged() {
    let dir = TempDir::new().expect("temp dir");
    let (docs, reps) = (documents(dir.path()), reports(dir.path()));
    let before = files(dir.path());
    assert!(SqliteStore::open_read_only(&reps).is_err());
    assert!(SqliteReports::open_read_only(&docs).is_err());
    assert_eq!(files(dir.path()), before);
    sql(&docs, "PRAGMA user_version = 3;");
    refused_untouched(dir.path(), &docs, "newer version");
}

#[test]
fn wal_mode_and_a_stray_wal_file_are_refused_without_sidecars() {
    let dir = TempDir::new().expect("temp dir");
    let db = documents(dir.path());
    sql(&db, "PRAGMA journal_mode = WAL;");
    assert_eq!(files(dir.path()).len(), 1, "closed with no sidecar");
    refused_untouched(dir.path(), &db, "WAL mode");

    let dir = TempDir::new().expect("temp dir");
    let db = documents(dir.path());
    fs::write(dir.path().join("docs.db-wal"), b"stray").expect("write");
    refused_untouched(dir.path(), &db, "stray -wal");
}

#[test]
fn a_hot_journal_is_refused_and_left_for_a_writer_to_recover() {
    // Copy a database and its journal in the middle of a large transaction: what
    // a writer that died leaves behind.
    let (live, dead) = (
        TempDir::new().expect("temp dir"),
        TempDir::new().expect("temp dir"),
    );
    let db = documents(live.path());
    let writer = Raw::open(&db).expect("open");
    writer
        .execute_batch(
            "PRAGMA cache_size = 1; BEGIN IMMEDIATE;
             WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 200)
             INSERT INTO doc_rev (path, rev, parent, hash, at, body)
             SELECT 'p' || i, 1, NULL, 'h', 0, hex(zeroblob(2000)) FROM n;",
        )
        .expect("uncommitted writes");
    for name in ["docs.db", "docs.db-journal"] {
        fs::copy(live.path().join(name), dead.path().join(name)).expect("copy");
    }
    let copy = dead.path().join("docs.db");
    let before = files(dead.path());
    assert!(SqliteStore::open_read_only(&copy).is_err());
    assert_eq!(files(dead.path()), before);
    let recovered = SqliteStore::open(&copy).expect("a writer recovers it");
    assert_eq!(recovered.list("").expect("list"), [path("a.md")]);
}

#[test]
fn a_valid_store_is_read_and_left_unchanged() {
    let dir = TempDir::new().expect("temp dir");
    let (docs_db, reports_db) = (documents(dir.path()), reports(dir.path()));
    let before = files(dir.path());

    let mut docs = SqliteStore::open_read_only(&docs_db).expect("documents");
    let mut reps = SqliteReports::open_read_only(&reports_db).expect("reports");
    assert_eq!(docs.list("").expect("list"), [path("a.md")]);
    let doc = docs.read(&path("a.md"), None).expect("read");
    assert_eq!(doc.body, "first");
    assert_eq!(docs.history(&path("a.md")).expect("history").len(), 1);
    assert_eq!(reps.reports().expect("reports"), [report_path()]);
    assert_eq!(reps.report(&report_path()).expect("get"), Some(report()));
    assert!(reps.snapshot(&query().key()).expect("snapshot").is_some());

    let refused = docs.write(&path("b.md"), "no", None, 2_000);
    assert!(matches!(refused, Err(Error::Io(_))), "{refused:?}");
    let refused = docs.write(&path("a.md"), "no", Some(doc.rev.id), 2_000);
    assert!(matches!(refused, Err(Error::Io(_))), "{refused:?}");
    assert!(reps.put_report(report()).is_err());
    let snap = Snapshot {
        at: 9,
        rows: Vec::new(),
    };
    assert!(reps.put_snapshot("k", snap).is_err());

    drop((docs, reps));
    assert_eq!(files(dir.path()), before);
}

#[test]
fn a_store_being_written_is_read_at_its_last_commit() {
    let dir = TempDir::new().expect("temp dir");
    let db = documents(dir.path());
    let writer = Raw::open(&db).expect("open");
    writer
        .execute_batch(
            "BEGIN IMMEDIATE; INSERT INTO doc_rev (path, rev, parent, hash, at, body)
             VALUES ('b.md', 1, NULL, 'h', 0, 'b');",
        )
        .expect("uncommitted write");
    let reader = SqliteStore::open_read_only(&db).expect("open during a write");
    assert_eq!(reader.list("").expect("list"), [path("a.md")]);
    writer.execute_batch("COMMIT").expect("commit");
    let both = reader.list("").expect("list");
    assert_eq!(both, [path("a.md"), path("b.md")]);
}

#[test]
fn open_existing_writes_a_current_store_and_creates_nothing() {
    let dir = TempDir::new().expect("temp dir");
    let db = documents(dir.path());
    let mut store = SqliteStore::open_existing(&db).expect("current");
    let head = store.read(&path("a.md"), None).expect("read").rev.id;
    store
        .write(&path("a.md"), "second", Some(head), 2_000)
        .expect("write");
    drop(store);
    let read = SqliteStore::open_read_only(&db).expect("reopen");
    assert_eq!(read.read(&path("a.md"), None).expect("read").body, "second");
    assert_eq!(files(dir.path()).len(), 1, "no backup or sidecar");
}

#[test]
fn open_existing_refuses_what_open_would_create_or_initialise() {
    let dir = TempDir::new().expect("temp dir");
    let db = dir.path().join("x.db");
    assert!(SqliteStore::open_existing(&db).is_err());
    assert!(files(dir.path()).is_empty(), "missing stays missing");
    let cases = [
        "",
        "PRAGMA user_version = 0; VACUUM;",
        "CREATE TABLE t (x);",
    ];
    for statements in cases {
        fs::write(&db, b"").expect("empty");
        if !statements.is_empty() {
            sql(&db, statements);
        }
        let before = files(dir.path());
        assert!(
            SqliteStore::open_existing(&db).is_err(),
            "{statements:?} was opened"
        );
        assert_eq!(files(dir.path()), before, "{statements:?}");
        fs::remove_file(&db).expect("remove");
    }
}

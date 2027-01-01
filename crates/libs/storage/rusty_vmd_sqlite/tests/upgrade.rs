//! The move from documents format 1 to format 2 (D1110), on temporary files.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use rusqlite::Connection as Raw;
use rusty_sqlite::rusqlite;
use rusty_vmd::{DocPath, DocStore, Rev};
use rusty_vmd_sqlite::SqliteStore;
use tempfile::TempDir;

/// The whole of a format 1 database, as earlier builds created it.
const V1: &str = "PRAGMA application_id = 1447904339; PRAGMA user_version = 1;
CREATE TABLE doc_rev (
    path   TEXT    NOT NULL,
    rev    INTEGER NOT NULL,
    parent INTEGER,
    hash   TEXT    NOT NULL,
    at     INTEGER NOT NULL,
    body   TEXT    NOT NULL,
    PRIMARY KEY (path, rev)
) WITHOUT ROWID;";

const PATHS: usize = 50;
const REVS: usize = 4;

fn path(p: &str) -> DocPath {
    DocPath::parse(p).expect("test path")
}

fn body(doc: usize, rev: usize) -> String {
    format!("document {doc}\nrevision {rev}\n\u{e9}\0end")
}

/// A format 1 database with [`PATHS`] documents of [`REVS`] revisions each.
fn populated(dir: &Path) -> PathBuf {
    let db = dir.join("docs.db");
    let mut raw = Raw::open(&db).expect("create");
    raw.execute_batch(V1).expect("schema");
    let tx = raw.transaction().expect("begin");
    for doc in 0..PATHS {
        for rev in 1..=REVS {
            let body = body(doc, rev);
            tx.execute(
                "INSERT INTO doc_rev VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                rusqlite::params![
                    format!("d{}/n{doc}.md", doc % 3),
                    rev as i64,
                    (rev > 1).then(|| rev as i64 - 1),
                    Rev::derived(&body, 0).hash,
                    (doc * 10 + rev) as i64,
                    body,
                ],
            )
            .expect("insert");
        }
    }
    tx.commit().expect("commit");
    db
}

/// Every revision the store holds, by path and number.
fn contents(store: &SqliteStore) -> BTreeMap<(String, u64), (String, u64)> {
    let mut all = BTreeMap::new();
    for doc in store.list("").expect("list") {
        for rev in store.history(&doc).expect("history") {
            let read = store.read(&doc, Some(rev.at)).expect("read");
            assert_eq!(read.rev, rev);
            all.insert((doc.to_string(), rev.id.0), (read.body, rev.at));
        }
    }
    all
}

fn version(db: &Path) -> i64 {
    let raw = Raw::open(db).expect("open");
    raw.pragma_query_value(None, "user_version", |r| r.get(0))
        .expect("version")
}

fn beside(db: &Path) -> PathBuf {
    let mut copy = db.as_os_str().to_owned();
    copy.push(".v1.bak");
    copy.into()
}

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<_> = std::fs::read_dir(dir)
        .expect("list")
        .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn a_read_only_open_reads_format_1_and_changes_nothing() {
    let dir = TempDir::new().expect("temp dir");
    let db = populated(dir.path());
    let before = std::fs::read(&db).expect("read");
    let store = SqliteStore::open_read_only(&db).expect("open");
    assert_eq!(contents(&store).len(), PATHS * REVS);
    drop(store);
    assert_eq!(std::fs::read(&db).expect("read"), before);
    assert_eq!(names(dir.path()), ["docs.db"]);
}

#[test]
fn a_read_write_open_moves_every_row_to_format_2_after_copying_the_file() {
    let dir = TempDir::new().expect("temp dir");
    let db = populated(dir.path());
    let original = std::fs::read(&db).expect("read");
    let reader = SqliteStore::open_read_only(&db).expect("open");
    let before = contents(&reader);

    let mut store = SqliteStore::open(&db).expect("upgrade");
    assert_eq!(version(&db), 2);
    assert_eq!(contents(&store), before);
    assert_eq!(std::fs::read(beside(&db)).expect("copy"), original);

    // A reader that was already open sees a deletion made after the upgrade.
    let gone = path("d0/n0.md");
    let head = store.read(&gone, None).expect("head").rev.id;
    store.delete(&gone, head, 9_000).expect("delete");
    assert_eq!(reader.list("").expect("list").len(), PATHS - 1);
    assert!(reader.read(&gone, None).is_err());
    drop((store, reader));

    // Opening it again copies nothing.
    let upgraded = std::fs::read(&db).expect("read");
    drop(SqliteStore::open(&db).expect("open"));
    assert_eq!(std::fs::read(&db).expect("read"), upgraded);
    assert_eq!(names(dir.path()), ["docs.db", "docs.db.v1.bak"]);
}

#[test]
fn another_file_where_the_copy_goes_stops_the_upgrade() {
    let dir = TempDir::new().expect("temp dir");
    let db = populated(dir.path());
    let before = std::fs::read(&db).expect("read");
    std::fs::write(beside(&db), b"someone else's").expect("write");
    let refused = SqliteStore::open(&db).err().expect("refused").to_string();
    assert!(refused.contains("docs.db.v1.bak"), "{refused}");
    assert_eq!(std::fs::read(&db).expect("read"), before);
    assert_eq!(std::fs::read(beside(&db)).expect("read"), b"someone else's");

    // The same bytes there already, as an interrupted upgrade leaves, will do.
    std::fs::write(beside(&db), &before).expect("write");
    drop(SqliteStore::open(&db).expect("upgrade"));
    assert_eq!(version(&db), 2);
}

#[test]
fn a_database_that_is_not_format_1_after_all_is_left_alone() {
    let dir = TempDir::new().expect("temp dir");
    let db = populated(dir.path());
    Raw::open(&db)
        .expect("open")
        .execute_batch("CREATE TABLE extra (x);")
        .expect("add a table");
    let before = std::fs::read(&db).expect("read");
    assert!(SqliteStore::open(&db).is_err());
    assert_eq!(std::fs::read(&db).expect("read"), before);
    assert_eq!(names(dir.path()), ["docs.db"]);
}

#[test]
fn open_existing_does_not_upgrade_format_1() {
    let dir = TempDir::new().expect("temp dir");
    let db = populated(dir.path());
    let before = std::fs::read(&db).expect("read");
    let refused = SqliteStore::open_existing(&db)
        .err()
        .expect("format 1 was opened");
    assert!(refused.to_string().contains("older format"), "{refused}");
    assert_eq!(std::fs::read(&db).expect("read"), before);
    assert_eq!(names(dir.path()), ["docs.db"]);
}

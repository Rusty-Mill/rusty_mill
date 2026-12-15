use rusty_vmd::{ChangeKind, Differ, DocPath, DocStore, Error, MemStore, RevId, Vmd};
use rusty_vmd_sqlite::SqliteStore;

fn p(s: &str) -> DocPath {
    DocPath::parse(s).unwrap()
}

fn sqlite() -> SqliteStore {
    SqliteStore::open_in_memory().unwrap()
}

/// Conformance: behaviour every `DocStore` with history must share. Run against
/// the `MemStore` reference and the SQLite adapter.
fn conforms(mk: impl Fn() -> Box<dyn DocStore>) {
    versions_and_read_at(&mut *mk());
    stale_or_missing_base_conflicts(&mut *mk());
    a_b_a_token_is_stale(&mut *mk());
    list_is_sorted_and_prefix_filtered(&mut *mk());
    file_and_directory_cannot_share_a_path(&mut *mk());
    missing_is_not_found(&*mk());
}

fn versions_and_read_at(s: &mut dyn DocStore) {
    let r1 = s.write(&p("a.md"), "one", None, 10).unwrap();
    let r2 = s.write(&p("a.md"), "two", Some(r1.id), 20).unwrap();
    assert_eq!((r1.id, r1.parent), (RevId(1), None));
    assert_eq!((r2.id, r2.parent), (RevId(2), Some(RevId(1))));
    assert_eq!(s.read(&p("a.md"), None).unwrap().body, "two");
    assert_eq!(s.read(&p("a.md"), Some(15)).unwrap().body, "one");
    assert_eq!(s.read(&p("a.md"), Some(20)).unwrap().body, "two");
    assert!(matches!(
        s.read(&p("a.md"), Some(9)),
        Err(Error::NotFound(_))
    ));
    assert_eq!(s.history(&p("a.md")).unwrap(), vec![r1, r2]);
    assert!(s.history(&p("none.md")).unwrap().is_empty());
}

fn stale_or_missing_base_conflicts(s: &mut dyn DocStore) {
    let r1 = s.write(&p("a.md"), "one", None, 1).unwrap();
    assert!(matches!(
        s.write(&p("a.md"), "x", None, 2),
        Err(Error::Conflict { .. })
    ));
    assert!(matches!(
        s.write(&p("b.md"), "x", Some(RevId(1)), 2),
        Err(Error::Conflict { .. })
    ));
    s.write(&p("a.md"), "two", Some(r1.id), 3).unwrap();
    assert!(matches!(
        s.write(&p("a.md"), "x", Some(r1.id), 4),
        Err(Error::Conflict { .. })
    ));
    assert_eq!(s.read(&p("a.md"), None).unwrap().body, "two");
}

fn a_b_a_token_is_stale(s: &mut dyn DocStore) {
    let t1 = s.write(&p("a.md"), "A", None, 1).unwrap();
    let t2 = s.write(&p("a.md"), "B", Some(t1.id), 2).unwrap();
    s.write(&p("a.md"), "A", Some(t2.id), 3).unwrap();
    assert!(matches!(
        s.write(&p("a.md"), "C", Some(t1.id), 4),
        Err(Error::Conflict { .. })
    ));
}

fn list_is_sorted_and_prefix_filtered(s: &mut dyn DocStore) {
    for (path, ts) in [("b/z.md", 1), ("a.md", 2), ("ab", 3)] {
        s.write(&p(path), "x", None, ts).unwrap();
    }
    s.write(&p("a.md"), "y", Some(RevId(1)), 4).unwrap();
    let names = |prefix| {
        s.list(prefix)
            .unwrap()
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        names(""),
        ["a.md", "ab", "b/z.md"],
        "one entry per path, sorted"
    );
    assert_eq!(names("b/"), ["b/z.md"]);
    assert!(names("zzz").is_empty());
}

fn file_and_directory_cannot_share_a_path(s: &mut dyn DocStore) {
    s.write(&p("a"), "file", None, 1).unwrap();
    assert!(matches!(
        s.write(&p("a/b.md"), "x", None, 2),
        Err(Error::PathConflict { .. })
    ));
    s.write(&p("d/b.md"), "x", None, 3).unwrap();
    assert!(matches!(
        s.write(&p("d"), "x", None, 4),
        Err(Error::PathConflict { .. })
    ));
    assert!(matches!(
        s.write(&p("d/b.md/c"), "x", None, 5),
        Err(Error::PathConflict { .. })
    ));
    // Siblings and exact updates are fine.
    s.write(&p("ab"), "x", None, 6).unwrap();
    s.write(&p("d/c.md"), "x", None, 7).unwrap();
    s.write(&p("d/b.md"), "y", Some(RevId(1)), 8).unwrap();
}

fn missing_is_not_found(s: &dyn DocStore) {
    assert!(matches!(
        s.read(&p("nope.md"), None),
        Err(Error::NotFound(_))
    ));
}

#[test]
fn mem_store_conforms() {
    conforms(|| Box::new(MemStore::new()));
}

#[test]
fn sqlite_store_conforms() {
    conforms(|| Box::new(sqlite()));
}

#[test]
fn revisions_and_history_survive_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("vmd.db");
    let t1 = {
        let mut s = SqliteStore::open(&db).unwrap();
        let t1 = s.write(&p("a.md"), "A", None, 1).unwrap();
        s.write(&p("a.md"), "B", Some(t1.id), 2).unwrap();
        t1
    };
    let mut s = SqliteStore::open(&db).unwrap();
    assert_eq!(s.history(&p("a.md")).unwrap().len(), 2);
    assert_eq!(s.read(&p("a.md"), None).unwrap().rev.id, RevId(2));
    assert!(matches!(
        s.write(&p("a.md"), "C", Some(t1.id), 3),
        Err(Error::Conflict { .. })
    ));
    s.write(&p("a.md"), "C", Some(RevId(2)), 3).unwrap();
}

#[test]
fn a_failed_write_leaves_nothing_behind() {
    let mut s = sqlite();
    assert!(s.write(&p("a.md"), "x", Some(RevId(9)), 1).is_err());
    assert!(
        s.write(&p("b.md"), "x", None, u64::MAX).is_err(),
        "ts beyond i64"
    );
    assert!(s.list("").unwrap().is_empty());
}

#[test]
fn hash_is_the_body_sha256_and_bodies_round_trip_exactly() {
    let mut s = sqlite();
    let body = "# Título\r\n\0 \"quote\" 'x' %_\n";
    let rev = s.write(&p("a.md"), body, None, 1).unwrap();
    assert_eq!(rev.hash, rusty_vmd::Rev::derived(body, 1).hash);
    assert_eq!(s.read(&p("a.md"), None).unwrap().body, body);
    assert_eq!(s.read(&p("a.md"), None).unwrap().rev, rev);
}

#[test]
fn prefix_with_sql_wildcards_is_literal() {
    let mut s = sqlite();
    s.write(&p("a_b/x.md"), "x", None, 1).unwrap();
    s.write(&p("axb/x.md"), "x", None, 1).unwrap();
    assert_eq!(s.list("a_b/").unwrap().len(), 1);
    assert_eq!(s.list("a%").unwrap().len(), 0);
}

#[test]
fn works_behind_the_vmd_surface() {
    let mut v = Vmd::new(sqlite(), MemStore::new());
    v.write(&p("a.md"), "hi", None, 1).unwrap();
    assert_eq!(v.open("a.md").unwrap(), "hi");
    assert_eq!(v.list().unwrap().len(), 1);
}

mod foreign_files {
    use super::*;
    use rusty_sqlite::rusqlite::Connection;
    use std::fs;
    use std::path::Path;

    /// File names and bytes of every file in `dir`, to prove nothing changed.
    fn snapshot(dir: &Path) -> Vec<(String, Vec<u8>)> {
        let mut v: Vec<_> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap())
            .map(|e| {
                (
                    e.file_name().to_string_lossy().into_owned(),
                    fs::read(e.path()).unwrap(),
                )
            })
            .collect();
        v.sort();
        v
    }

    fn foreign(db: &Path, setup: &str) {
        let c = Connection::open(db).unwrap();
        c.execute_batch(setup).unwrap();
    }

    fn refused(setup: &str) {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("x.db");
        foreign(&db, setup);
        let before = snapshot(dir.path());
        assert!(
            matches!(SqliteStore::open(&db), Err(Error::Io(_))),
            "{setup}"
        );
        assert_eq!(
            snapshot(dir.path()),
            before,
            "unchanged, no sidecars: {setup}"
        );
    }

    #[test]
    fn unrelated_files_are_refused_untouched() {
        refused("CREATE TABLE t (x);");
        refused("PRAGMA journal_mode = WAL; CREATE TABLE t (x);");
        refused("PRAGMA user_version = 1; CREATE TABLE t (x);");
        refused("PRAGMA journal_mode = WAL; PRAGMA user_version = 1; CREATE TABLE t (x);");
        refused("PRAGMA application_id = 7; CREATE TABLE t (x);");
        refused("PRAGMA journal_mode = WAL;");
    }

    #[test]
    fn a_non_sqlite_file_is_refused_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("x.db");
        fs::write(&db, "just some text ".repeat(20)).unwrap();
        let before = snapshot(dir.path());
        assert!(SqliteStore::open(&db).is_err());
        assert_eq!(snapshot(dir.path()), before);
    }

    #[test]
    fn our_application_id_with_another_schema_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("x.db");
        foreign(&db, "PRAGMA application_id = 1447904339; PRAGMA user_version = 1; CREATE TABLE doc_rev (x);");
        let before = snapshot(dir.path());
        assert!(matches!(SqliteStore::open(&db), Err(Error::Io(_))));
        assert_eq!(snapshot(dir.path()), before);
    }

    #[test]
    fn new_and_empty_files_are_adopted() {
        let dir = tempfile::tempdir().unwrap();
        let absent = dir.path().join("absent.db");
        let zero = dir.path().join("zero.db");
        let empty = dir.path().join("empty.db");
        fs::write(&zero, "").unwrap();
        foreign(&empty, "PRAGMA user_version = 0;");
        for db in [&absent, &zero, &empty] {
            let mut s = SqliteStore::open(db).unwrap();
            s.write(&p("a.md"), "x", None, 1).unwrap();
        }
        assert!(SqliteStore::open(&absent).is_ok(), "now ours, reopens");
        assert!(!dir.path().join("absent.db-wal").exists());
    }
}

#[test]
fn a_settled_copy_is_a_consistent_snapshot_and_a_new_lineage() {
    let dir = tempfile::tempdir().unwrap();
    let (db, copy) = (dir.path().join("a.db"), dir.path().join("copy.db"));
    let mut s = SqliteStore::open(&db).unwrap();
    let r1 = s.write(&p("a.md"), "one", None, 1).unwrap();
    s.write(&p("a.md"), "two", Some(r1.id), 2).unwrap();
    std::fs::copy(&db, &copy).unwrap(); // idle store: no write in flight
    let r3 = s.write(&p("a.md"), "three", Some(RevId(2)), 3).unwrap();
    let mut restored = SqliteStore::open(&copy).unwrap();
    assert_eq!(
        restored.history(&p("a.md")).unwrap().len(),
        2,
        "latest committed revision"
    );
    assert_eq!(restored.read(&p("a.md"), None).unwrap().body, "two");
    // Same revision number, different lineage: a token from the original is not
    // portable, which is why handles are reopened when switching lineage.
    let fork = restored
        .write(&p("a.md"), "fork", Some(RevId(2)), 3)
        .unwrap();
    assert_eq!(fork.id, r3.id);
    assert_ne!(fork.hash, r3.hash);
}

#[test]
fn differ_sees_a_second_connection_writing() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("vmd.db");
    let mut a = SqliteStore::open(&db).unwrap();
    let mut b = SqliteStore::open(&db).unwrap();
    let mut d = Differ::primed(&a).unwrap();
    let r1 = b.write(&p("n.md"), "one", None, 1).unwrap();
    let got = d.poll(&a).unwrap();
    assert_eq!(
        (got[0].path.as_str(), got[0].kind),
        ("n.md", ChangeKind::Created)
    );
    assert!(d.poll(&a).unwrap().is_empty());
    b.write(&p("n.md"), "two", Some(r1.id), 2).unwrap();
    assert_eq!(d.poll(&a).unwrap()[0].kind, ChangeKind::Updated);
    // The writer's own store is not special: `a` can write and be seen too.
    a.write(&p("m.md"), "x", None, 3).unwrap();
    assert_eq!(d.poll(&b).unwrap()[0].kind, ChangeKind::Created);
}

/// The watch sees a second writer through a read-only handle (card #1794).
#[test]
fn a_watch_sees_documents_written_by_another_handle() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("docs.db");
    let mut writer = SqliteStore::open(&path).unwrap();
    let reader = SqliteStore::open_read_only(&path).unwrap();
    let mut differ = rusty_vmd::Differ::new();
    let every = std::time::Duration::from_millis(5);
    let watch = rusty_vmd::spawn_watch(every, move || differ.poll(&reader)).unwrap();
    let doc = rusty_vmd::DocPath::parse("a.md").unwrap();
    rusty_vmd::DocStore::write(&mut writer, &doc, "a", None, 1).unwrap();
    let patience = std::time::Duration::from_secs(10);
    let change = watch.changes().recv_timeout(patience).unwrap().unwrap();
    assert_eq!(change.path, doc);
}

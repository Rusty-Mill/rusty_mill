use rusty_vmd::{DocPath, DocStore, Error, MemStore, RevId, Vmd};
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

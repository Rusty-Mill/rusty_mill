use rusty_json::Value;
use rusty_sqlite::rusqlite::Connection;
use rusty_vmd::{
    DocPath, Error, MemStore, Query, Report, ReportPath, ReportStore, Snapshot, Source, ViewDef,
    Vmd,
};
use rusty_vmd_sqlite::{SqliteReports, SqliteStore};
use std::collections::BTreeMap;

fn rp(s: &str) -> ReportPath {
    ReportPath::parse(s).unwrap()
}

fn query() -> Query {
    let args = Value::parse(r#"{"b":[1,"x",null],"a":{"n":2.5,"t":true}}"#).unwrap();
    Query {
        source: "mill_board".into(),
        op: "roadmap".into(),
        args,
    }
}

fn report(path: &str) -> Report {
    Report {
        path: rp(path),
        def: ViewDef {
            template: "# {{ project }}\n{% for c in cards %}- {{ c.title }}\n{% endfor %}".into(),
            vars: BTreeMap::from([("project".into(), "demo \"q\" é".into())]),
            queries: BTreeMap::from([("cards".into(), query())]),
        },
    }
}

fn snap(at: u64, titles: &[&str]) -> Snapshot {
    let rows = titles
        .iter()
        .map(|t| Value::parse(&format!(r#"{{"title":"{t}"}}"#)).unwrap())
        .collect();
    Snapshot { at, rows }
}

/// Behaviour every `ReportStore` must share: `MemStore` is the reference.
fn conforms(mk: impl Fn() -> Box<dyn ReportStore>) {
    definitions_round_trip_and_replace(&mut *mk());
    reports_are_sorted(&mut *mk());
    file_and_directory_cannot_share_a_path(&mut *mk());
    snapshots_are_keyed_and_replaced(&mut *mk());
    missing_is_none(&*mk());
    removal_drops_only_that_report(&mut *mk());
}

fn removal_drops_only_that_report(s: &mut dyn ReportStore) {
    s.put_report(report("reports/a.md")).unwrap();
    s.put_report(report("reports/b.md")).unwrap();
    let (a, gone) = (rp("reports/a.md"), rp("reports/none.md"));
    assert_eq!(s.remove_reports(&[a.clone(), gone]).unwrap(), 1);
    assert_eq!(s.remove_reports(&[a]).unwrap(), 0);
    assert_eq!(s.report(&rp("reports/a.md")).unwrap(), None);
    assert_eq!(s.reports().unwrap(), [rp("reports/b.md")]);
    // The path is free again, even for a directory.
    s.put_report(report("reports/a/c.md")).unwrap();
}

fn definitions_round_trip_and_replace(s: &mut dyn ReportStore) {
    let r = report("reports/a.md");
    s.put_report(r.clone()).unwrap();
    assert_eq!(s.report(&r.path).unwrap(), Some(r.clone()));
    let mut r2 = r;
    r2.def.template = "changed".into();
    s.put_report(r2.clone()).unwrap();
    assert_eq!(s.report(&r2.path).unwrap(), Some(r2));
    assert_eq!(s.reports().unwrap().len(), 1);
}

fn reports_are_sorted(s: &mut dyn ReportStore) {
    for p in ["reports/b.md", "reports/a/z.md", "reports/a.md"] {
        s.put_report(report(p)).unwrap();
    }
    let got: Vec<_> = s.reports().unwrap().iter().map(|p| p.to_string()).collect();
    assert_eq!(got, ["reports/a.md", "reports/a/z.md", "reports/b.md"]);
}

fn file_and_directory_cannot_share_a_path(s: &mut dyn ReportStore) {
    s.put_report(report("reports/a")).unwrap();
    assert!(matches!(
        s.put_report(report("reports/a/b.md")),
        Err(Error::PathConflict { .. })
    ));
    s.put_report(report("reports/ab")).unwrap();
    s.put_report(report("reports/d/e.md")).unwrap();
    assert!(matches!(
        s.put_report(report("reports/d")),
        Err(Error::PathConflict { .. })
    ));
    assert_eq!(s.reports().unwrap().len(), 3);
}

fn snapshots_are_keyed_and_replaced(s: &mut dyn ReportStore) {
    let key = query().key();
    s.put_snapshot(&key, snap(5, &["one"])).unwrap();
    s.put_snapshot("other", snap(6, &[])).unwrap();
    assert_eq!(s.snapshot(&key).unwrap(), Some(snap(5, &["one"])));
    s.put_snapshot(&key, snap(9, &["two", "three"])).unwrap();
    assert_eq!(s.snapshot(&key).unwrap(), Some(snap(9, &["two", "three"])));
    assert_eq!(s.snapshot("other").unwrap(), Some(snap(6, &[])));
}

fn missing_is_none(s: &dyn ReportStore) {
    assert_eq!(s.report(&rp("reports/none.md")).unwrap(), None);
    assert_eq!(s.snapshot("none").unwrap(), None);
    assert!(s.reports().unwrap().is_empty());
}

#[test]
fn mem_store_conforms() {
    conforms(|| Box::new(MemStore::new()));
}

#[test]
fn sqlite_reports_conform() {
    conforms(|| Box::new(SqliteReports::open_in_memory().unwrap()));
}

#[test]
fn reports_and_snapshots_survive_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("r.db");
    let (r, key) = (report("reports/a.md"), query().key());
    {
        let mut s = SqliteReports::open(&db).unwrap();
        s.put_report(r.clone()).unwrap();
        s.put_snapshot(&key, snap(7, &["kept"])).unwrap();
    }
    let s = SqliteReports::open(&db).unwrap();
    assert_eq!(s.report(&r.path).unwrap(), Some(r));
    assert_eq!(s.snapshot(&key).unwrap(), Some(snap(7, &["kept"])));
}

#[test]
fn a_refused_put_leaves_the_store_unchanged() {
    let mut s = SqliteReports::open_in_memory().unwrap();
    s.put_report(report("reports/a")).unwrap();
    assert!(s.put_report(report("reports/a/b.md")).is_err());
    assert_eq!(s.reports().unwrap(), vec![rp("reports/a")]);
}

#[test]
fn a_timestamp_beyond_i64_is_refused_not_wrapped() {
    let mut s = SqliteReports::open_in_memory().unwrap();
    let bad = Snapshot {
        at: u64::MAX,
        rows: vec![],
    };
    assert!(matches!(s.put_snapshot("k", bad), Err(Error::Io(_))));
    assert_eq!(s.snapshot("k").unwrap(), None);
}

#[test]
fn a_corrupt_definition_is_an_error_not_a_panic() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("r.db");
    drop(SqliteReports::open(&db).unwrap());
    let c = Connection::open(&db).unwrap();
    c.execute(
        "INSERT INTO report VALUES ('reports/x.md', '{\"template\":1}')",
        [],
    )
    .unwrap();
    c.execute("INSERT INTO snapshot VALUES ('k', 1, 'not json')", [])
        .unwrap();
    drop(c);
    let s = SqliteReports::open(&db).unwrap();
    assert!(matches!(s.report(&rp("reports/x.md")), Err(Error::Io(_))));
    assert!(matches!(s.snapshot("k"), Err(Error::Io(_))));
}

#[test]
fn foreign_and_document_databases_are_refused_untouched() {
    let dir = tempfile::tempdir().unwrap();
    let docs = dir.path().join("docs.db");
    drop(SqliteStore::open(&docs).unwrap());
    let foreign = dir.path().join("f.db");
    Connection::open(&foreign)
        .unwrap()
        .execute_batch("CREATE TABLE t (x);")
        .unwrap();
    for db in [&docs, &foreign] {
        let before = std::fs::read(db).unwrap();
        assert!(matches!(SqliteReports::open(db), Err(Error::Io(_))));
        assert_eq!(std::fs::read(db).unwrap(), before);
    }
    // And the reverse: a report database is not a document store.
    let reports = dir.path().join("r.db");
    drop(SqliteReports::open(&reports).unwrap());
    assert!(matches!(SqliteStore::open(&reports), Err(Error::Io(_))));
}

struct Board;

impl Source for Board {
    fn name(&self) -> &str {
        "mill_board"
    }
    fn query(&self, _op: &str, _args: &Value) -> Result<Vec<Value>, Error> {
        Ok(snap(0, &["card one"]).rows)
    }
}

#[test]
fn works_behind_the_vmd_surface_and_across_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("r.db");
    let open = || {
        Vmd::new(
            SqliteStore::open_in_memory().unwrap(),
            SqliteReports::open(&db).unwrap(),
        )
    };
    let mut v = open();
    v.put_report(report("reports/a.md")).unwrap();
    assert!(matches!(
        v.open("reports/a.md"),
        Err(Error::MissingSnapshot { .. })
    ));
    v.refresh(&Board, &query(), 3).unwrap();
    let body = v.open("reports/a.md").unwrap();
    assert_eq!(body, "# demo \"q\" é\n- card one\n");
    let etag = v.etag("reports/a.md").unwrap();
    v.write(&DocPath::parse("n.md").unwrap(), "hi", None, 1)
        .unwrap();
    drop(v);
    let v = open();
    assert_eq!(v.open("reports/a.md").unwrap(), body);
    assert_eq!(v.etag("reports/a.md").unwrap(), etag);
    let paths: Vec<_> = v.list().unwrap().into_iter().map(|e| e.path).collect();
    assert_eq!(paths, ["reports/a.md"], "docs were in a separate memory db");
}

fn nested(depth: usize) -> Value {
    Value::parse(&format!("{}1{}", "[".repeat(depth), "]".repeat(depth))).unwrap()
}

#[test]
fn what_cannot_be_read_back_is_refused_and_the_old_value_kept() {
    let mut s = SqliteReports::open_in_memory().unwrap();
    let good = report("reports/a.md");
    s.put_report(good.clone()).unwrap();
    let mut deep = good.clone();
    deep.def.queries.get_mut("cards").unwrap().args = nested(126);
    assert!(matches!(s.put_report(deep), Err(Error::Io(_))));
    assert_eq!(s.report(&good.path).unwrap(), Some(good));

    s.put_snapshot("k", snap(1, &["old"])).unwrap();
    let deep = Snapshot {
        at: 2,
        rows: vec![nested(128)],
    };
    assert!(matches!(s.put_snapshot("k", deep), Err(Error::Io(_))));
    assert_eq!(s.snapshot("k").unwrap(), Some(snap(1, &["old"])));
}

/// A second read-only handle sees what the writer commits (card #1794).
#[test]
fn differ_sees_reports_written_by_another_handle() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("reports.db");
    let mut writer = SqliteReports::open(&path).unwrap();
    let reader = SqliteReports::open_read_only(&path).unwrap();
    let mut differ = rusty_vmd::Differ::new();
    assert!(differ.poll_reports(&reader).unwrap().is_empty());
    writer
        .put_report(rusty_vmd::Report {
            path: rusty_vmd::ReportPath::parse("reports/a.md").unwrap(),
            def: rusty_vmd::ViewDef {
                template: "t".into(),
                vars: Default::default(),
                queries: Default::default(),
            },
        })
        .unwrap();
    let changes = differ.poll_reports(&reader).unwrap();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].kind, rusty_vmd::ChangeKind::Created);
}

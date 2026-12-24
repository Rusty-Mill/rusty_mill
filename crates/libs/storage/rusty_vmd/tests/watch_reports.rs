use rusty_json::Value;
use rusty_vmd::{
    ChangeKind, Differ, Error, MemStore, Query, Report, ReportChange, ReportPath, ReportStore,
    Snapshot, ViewDef,
};

fn path(s: &str) -> ReportPath {
    ReportPath::parse(s).unwrap()
}

fn ch(p: &str, kind: ChangeKind) -> ReportChange {
    ReportChange {
        path: path(p),
        kind,
    }
}

fn query() -> Query {
    Query {
        source: "s".into(),
        op: "o".into(),
        args: Value::object(),
    }
}

fn report(p: &str, template: &str) -> Report {
    Report {
        path: path(p),
        def: ViewDef {
            template: template.into(),
            vars: Default::default(),
            queries: [("q".to_string(), query())].into(),
        },
    }
}

fn snap(store: &mut MemStore, at: u64, rows: &[&str]) {
    let rows = rows.iter().map(|r| Value::from(*r)).collect();
    store
        .put_snapshot(&query().key(), Snapshot { at, rows })
        .unwrap();
}

#[test]
fn reports_created_then_updated_by_definition_or_rows() {
    let mut s = MemStore::new();
    let mut d = Differ::new();
    s.put_report(report("reports/b.md", "t")).unwrap();
    s.put_report(report("reports/a.md", "t")).unwrap();
    assert_eq!(
        d.poll_reports(&s).unwrap(),
        [
            ch("reports/a.md", ChangeKind::Created),
            ch("reports/b.md", ChangeKind::Created)
        ]
    );
    assert!(d.poll_reports(&s).unwrap().is_empty());

    s.put_report(report("reports/a.md", "u")).unwrap();
    assert_eq!(
        d.poll_reports(&s).unwrap(),
        [ch("reports/a.md", ChangeKind::Updated)]
    );

    // Never refreshed to refreshed with no rows is a change: it now renders.
    snap(&mut s, 1, &[]);
    assert_eq!(d.poll_reports(&s).unwrap().len(), 2);
    snap(&mut s, 2, &[]);
    assert!(
        d.poll_reports(&s).unwrap().is_empty(),
        "only the time moved"
    );
    snap(&mut s, 3, &["row"]);
    assert_eq!(d.poll_reports(&s).unwrap().len(), 2);
}

#[test]
fn removed_report_is_reported_once() {
    let mut s = MemStore::new();
    s.put_report(report("reports/a.md", "t")).unwrap();
    let mut d = Differ::new();
    d.poll_reports(&s).unwrap();
    let empty = MemStore::new();
    assert_eq!(
        d.poll_reports(&empty).unwrap(),
        [ch("reports/a.md", ChangeKind::Removed)]
    );
    assert!(d.poll_reports(&empty).unwrap().is_empty());
}

/// A report store whose snapshot reads fail.
struct Broken(MemStore);

impl ReportStore for Broken {
    fn put_report(&mut self, r: Report) -> Result<(), Error> {
        self.0.put_report(r)
    }
    fn report(&self, p: &ReportPath) -> Result<Option<Report>, Error> {
        self.0.report(p)
    }
    fn reports(&self) -> Result<Vec<ReportPath>, Error> {
        self.0.reports()
    }
    fn snapshot(&self, _: &str) -> Result<Option<Snapshot>, Error> {
        Err(Error::Io("disk".into()))
    }
    fn put_snapshot(&mut self, k: &str, s: Snapshot) -> Result<(), Error> {
        self.0.put_snapshot(k, s)
    }
}

#[test]
fn io_error_propagates_and_keeps_baseline() {
    let mut s = MemStore::new();
    s.put_report(report("reports/a.md", "t")).unwrap();
    let mut d = Differ::new();
    d.poll_reports(&s).unwrap();
    let broken = Broken(s.clone());
    assert_eq!(d.poll_reports(&broken), Err(Error::Io("disk".into())));
    assert!(d.poll_reports(&s).unwrap().is_empty());
}

#[test]
fn a_removed_report_is_reported_removed() {
    let mut store = MemStore::new();
    store.put_report(report("reports/a.md", "x")).unwrap();
    let mut d = Differ::new();
    d.poll_reports(&store).unwrap();
    assert_eq!(store.remove_reports(&[path("reports/a.md")]).unwrap(), 1);
    assert_eq!(store.remove_reports(&[path("reports/a.md")]).unwrap(), 0);
    assert_eq!(
        d.poll_reports(&store).unwrap(),
        [ch("reports/a.md", ChangeKind::Removed)]
    );
}

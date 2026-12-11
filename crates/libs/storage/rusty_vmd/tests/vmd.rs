use rusty_json::Value;
use rusty_vmd::{
    Described, DocPath, DocStore, Error, MemStore, Query, QueryState, Report, ReportPath, RevId,
    Source, ViewDef, Vmd,
};
use std::collections::BTreeMap;

type V = Vmd<MemStore, MemStore>;

fn vmd() -> V {
    Vmd::new(MemStore::new(), MemStore::new())
}

fn p(s: &str) -> DocPath {
    DocPath::parse(s).unwrap()
}

fn row(title: &str) -> Value {
    let mut v = Value::object();
    v.insert("title", title);
    v
}

struct Fixed(Vec<Value>);
impl Source for Fixed {
    fn name(&self) -> &str {
        "board"
    }
    fn query(&self, _: &str, _: &Value) -> Result<Vec<Value>, Error> {
        Ok(self.0.clone())
    }
}

fn query() -> Query {
    Query {
        source: "board".into(),
        op: "roadmap".into(),
        args: Value::object(),
    }
}

fn def() -> ViewDef {
    ViewDef {
        template: "# {{ project }}\n{% for c in cards %}- {{ c.title }}\n{% endfor %}".into(),
        vars: BTreeMap::from([("project".into(), "demo".into())]),
        queries: BTreeMap::from([("cards".into(), query())]),
    }
}

const R: &str = "reports/roadmap.md";

fn with_report(v: &mut V) {
    v.put_report(Report {
        path: ReportPath::parse(R).unwrap(),
        def: def(),
    })
    .unwrap();
}

#[test]
fn bad_paths_are_unrepresentable() {
    for bad in ["", "/a.md", "a//b.md", "a/../b.md", "./a.md", "a\\b.md"] {
        assert!(
            matches!(DocPath::parse(bad), Err(Error::BadPath(_))),
            "{bad}"
        );
        assert!(
            matches!(ReportPath::parse(bad), Err(Error::BadPath(_))),
            "{bad}"
        );
    }
}

#[test]
fn reports_prefix_is_reserved_for_reports_only() {
    assert!(matches!(DocPath::parse(R), Err(Error::Reserved(_))));
    assert!(matches!(DocPath::parse("reports"), Err(Error::Reserved(_))));
    assert!(matches!(
        ReportPath::parse("notes/a.md"),
        Err(Error::NotAReportPath(_))
    ));
    assert!(DocPath::parse("reportsx/a.md").is_ok());
}

#[test]
fn document_versions_and_read_at() {
    let mut v = vmd();
    let path = p("notes/a.md");
    let r1 = v.write(&path, "one", None, 10).unwrap();
    let r2 = v.write(&path, "two", Some(r1.id), 20).unwrap();
    assert_eq!(r2.parent, Some(r1.id));
    assert_ne!(r1.hash, r2.hash);
    assert_eq!(v.open("notes/a.md").unwrap(), "two");
    assert_eq!(v.read(&path, Some(15)).unwrap().body, "one");
    assert_eq!(v.read(&path, Some(20)).unwrap().rev, r2);
    assert!(matches!(v.read(&path, Some(5)), Err(Error::NotFound(_))));
}

#[test]
fn history_lists_revisions_oldest_first() {
    let mut s = MemStore::new();
    let path = p("a.md");
    let r1 = s.write(&path, "one", None, 1).unwrap();
    let r2 = s.write(&path, "two", Some(r1.id), 2).unwrap();
    assert_eq!(s.history(&path).unwrap(), vec![r1, r2]);
}

#[test]
fn stale_or_missing_base_conflicts() {
    let mut v = vmd();
    let path = p("a.md");
    let r1 = v.write(&path, "one", None, 1).unwrap();
    v.write(&path, "two", Some(r1.id), 2).unwrap();
    for base in [Some(r1.id), None, Some(RevId(9))] {
        assert!(matches!(
            v.write(&path, "x", base, 3),
            Err(Error::Conflict { .. })
        ));
    }
    assert_eq!(v.open("a.md").unwrap(), "two");
}

#[test]
fn report_renders_from_snapshot_and_is_deterministic() {
    let mut v = vmd();
    with_report(&mut v);
    v.refresh(&Fixed(vec![row("a"), row("b")]), &query(), 5)
        .unwrap();
    assert_eq!(v.open(R).unwrap(), "# demo\n- a\n- b\n");
    assert_eq!(v.etag(R).unwrap(), v.etag(R).unwrap());
}

#[test]
fn report_without_snapshot_refuses_and_empty_snapshot_renders() {
    let mut v = vmd();
    with_report(&mut v);
    assert!(matches!(v.open(R), Err(Error::MissingSnapshot { .. })));
    v.refresh(&Fixed(vec![]), &query(), 7).unwrap();
    assert_eq!(v.open(R).unwrap(), "# demo\n");
}

#[test]
fn refresh_changes_etag() {
    let mut v = vmd();
    with_report(&mut v);
    v.refresh(&Fixed(vec![row("a")]), &query(), 1).unwrap();
    let before = v.etag(R).unwrap();
    v.refresh(&Fixed(vec![row("b")]), &query(), 2).unwrap();
    assert_ne!(before, v.etag(R).unwrap());
}

#[test]
fn list_projects_documents_and_read_only_reports() {
    let mut v = vmd();
    with_report(&mut v);
    v.write(&p("notes/a.md"), "x", None, 1).unwrap();
    let got: Vec<_> = v
        .list()
        .unwrap()
        .into_iter()
        .map(|e| (e.path, e.read_only))
        .collect();
    assert_eq!(got, vec![("notes/a.md".into(), false), (R.into(), true)]);
}

#[test]
fn open_unknown_paths_are_not_found() {
    let v = vmd();
    assert!(matches!(v.open("nope.md"), Err(Error::NotFound(_))));
    assert!(matches!(v.open(R), Err(Error::NotFound(_))));
    assert!(matches!(v.open("a/../b"), Err(Error::BadPath(_))));
}

#[test]
fn describe_reports_kind_and_freshness() {
    let mut v = vmd();
    with_report(&mut v);
    let missing = BTreeMap::from([("cards".to_string(), QueryState::Missing)]);
    assert_eq!(
        v.describe(R).unwrap(),
        Described::Report { queries: missing }
    );
    v.refresh(&Fixed(vec![row("a")]), &query(), 42).unwrap();
    let ready = BTreeMap::from([("cards".to_string(), QueryState::Ready { observed_at: 42 })]);
    assert_eq!(v.describe(R).unwrap(), Described::Report { queries: ready });
    let rev = v.write(&p("d.md"), "x", None, 1).unwrap();
    assert_eq!(
        v.describe("d.md").unwrap(),
        Described::Document { head: rev }
    );
    assert!(matches!(v.describe("nope.md"), Err(Error::NotFound(_))));
}

#[test]
fn bad_template_is_an_error_not_a_panic() {
    let mut v = vmd();
    let mut d = def();
    d.template = "{% for %}".into();
    v.put_report(Report {
        path: ReportPath::parse(R).unwrap(),
        def: d,
    })
    .unwrap();
    v.refresh(&Fixed(vec![]), &query(), 1).unwrap();
    assert!(matches!(v.open(R), Err(Error::Template(_))));
}

#[test]
fn refresh_refuses_an_adapter_for_another_source() {
    struct Other;
    impl Source for Other {
        fn name(&self) -> &str {
            "other"
        }
        fn query(&self, _: &str, _: &Value) -> Result<Vec<Value>, Error> {
            Ok(vec![row("wrong")])
        }
    }
    let mut v = vmd();
    with_report(&mut v);
    assert!(matches!(
        v.refresh(&Other, &query(), 1),
        Err(Error::Source(_))
    ));
    assert!(matches!(v.open(R), Err(Error::MissingSnapshot { .. })));
}

#[test]
fn query_keys_do_not_collide_across_component_boundaries() {
    let q = |source: &str, op: &str| Query {
        source: source.into(),
        op: op.into(),
        args: Value::object(),
    };
    assert_ne!(q("a\u{1f}b", "c").key(), q("a", "b\u{1f}c").key());
    assert_ne!(q("a", "bc").key(), q("ab", "c").key());
    assert_eq!(q("a", "b").key(), q("a", "b").key());
}

#[test]
fn conflicts_is_segment_aware() {
    use rusty_vmd::conflicts;
    assert!(conflicts("a", "a/b"));
    assert!(conflicts("a/b/c", "a/b"));
    assert!(
        !conflicts("a", "a"),
        "equal paths are an update, not a conflict"
    );
    assert!(
        !conflicts("a", "ab"),
        "siblings sharing a prefix do not conflict"
    );
    assert!(!conflicts("a/b", "a/c"));
}

#[test]
fn file_and_directory_cannot_share_a_path_in_either_order() {
    let mut v = vmd();
    v.write(&p("a"), "file", None, 1).unwrap();
    assert!(matches!(
        v.write(&p("a/b.md"), "x", None, 2),
        Err(Error::PathConflict { .. })
    ));
    let mut v = vmd();
    v.write(&p("a/b.md"), "x", None, 1).unwrap();
    assert!(matches!(
        v.write(&p("a"), "file", None, 2),
        Err(Error::PathConflict { .. })
    ));
    assert!(matches!(
        v.write(&p("a/b.md/c"), "x", None, 2),
        Err(Error::PathConflict { .. })
    ));
}

#[test]
fn siblings_and_exact_updates_still_work() {
    let mut v = vmd();
    let r = v.write(&p("a/b.md"), "1", None, 1).unwrap();
    v.write(&p("a/c.md"), "x", None, 2).unwrap();
    v.write(&p("ab"), "x", None, 3).unwrap();
    v.write(&p("a/b.md"), "2", Some(r.id), 4).unwrap();
    assert_eq!(v.open("a/b.md").unwrap(), "2");
}

#[test]
fn reports_follow_the_same_rule_in_both_orders() {
    let rp = |s: &str| Report {
        path: ReportPath::parse(s).unwrap(),
        def: def(),
    };
    let mut v = vmd();
    v.put_report(rp("reports/a")).unwrap();
    assert!(matches!(
        v.put_report(rp("reports/a/b.md")),
        Err(Error::PathConflict { .. })
    ));
    v.put_report(rp("reports/a")).unwrap();
    let mut v = vmd();
    v.put_report(rp("reports/a/b.md")).unwrap();
    assert!(matches!(
        v.put_report(rp("reports/a")),
        Err(Error::PathConflict { .. })
    ));
    v.put_report(rp("reports/ab")).unwrap();
}

#[test]
fn projection_never_lists_a_file_and_directory_with_the_same_path() {
    let mut v = vmd();
    with_report(&mut v);
    v.write(&p("notes/a.md"), "x", None, 1).unwrap();
    v.write(&p("reportsx"), "x", None, 1).unwrap();
    let paths: Vec<_> = v.list().unwrap().into_iter().map(|e| e.path).collect();
    for a in &paths {
        for b in &paths {
            assert!(!rusty_vmd::conflicts(a, b), "{a} vs {b}");
        }
    }
}

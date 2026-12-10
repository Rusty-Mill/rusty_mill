use rusty_json::Value;
use rusty_vmd::{
    Described, DocPath, Error, MemStore, Query, QueryState, RevId, Source, ViewDef, Vmd,
};
use std::collections::BTreeMap;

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

fn roadmap() -> ViewDef {
    ViewDef {
        template: "# {{ project }}\n{% for c in cards %}- {{ c.title }}\n{% endfor %}".into(),
        vars: BTreeMap::from([("project".into(), "demo".into())]),
        queries: BTreeMap::from([("cards".into(), query())]),
    }
}

#[test]
fn bad_paths_are_unrepresentable() {
    for bad in ["", "/a.md", "a//b.md", "a/../b.md", "./a.md", "a\\b.md"] {
        assert!(
            matches!(DocPath::parse(bad), Err(Error::BadPath(_))),
            "{bad}"
        );
    }
}

#[test]
fn document_versions_and_time_travel() {
    let mut v = Vmd::new(MemStore::new());
    let path = p("notes/a.md");
    let r1 = v.write(&path, "one", None, 10).unwrap();
    let r2 = v.write(&path, "two", Some(r1.id), 20).unwrap();
    assert_eq!(r2.parent, Some(r1.id));
    assert_ne!(r1.hash, r2.hash);
    assert_eq!(v.open(&path).unwrap(), "two");
    assert_eq!(v.list(), vec![path]);
}

#[test]
fn stale_base_conflicts_and_create_over_existing_conflicts() {
    let mut v = Vmd::new(MemStore::new());
    let path = p("a.md");
    let r1 = v.write(&path, "one", None, 1).unwrap();
    v.write(&path, "two", Some(r1.id), 2).unwrap();
    assert!(matches!(
        v.write(&path, "x", Some(r1.id), 3),
        Err(Error::Conflict { .. })
    ));
    assert!(matches!(
        v.write(&path, "x", None, 3),
        Err(Error::Conflict { .. })
    ));
    assert!(matches!(
        v.write(&path, "x", Some(RevId(9)), 3),
        Err(Error::Conflict { .. })
    ));
    assert_eq!(v.open(&path).unwrap(), "two");
}

#[test]
fn view_renders_from_snapshot_and_is_deterministic() {
    let mut v = Vmd::new(MemStore::new());
    let path = p("docs/roadmap.md");
    v.put_view(path.clone(), roadmap()).unwrap();
    v.refresh(&Fixed(vec![row("a"), row("b")]), &query(), 5)
        .unwrap();
    let out = v.open(&path).unwrap();
    assert_eq!(out, "# demo\n- a\n- b\n");
    assert_eq!(v.etag(&path).unwrap(), v.etag(&path).unwrap());
}

#[test]
fn view_without_snapshot_refuses_and_empty_snapshot_renders() {
    let mut v = Vmd::new(MemStore::new());
    let path = p("r.md");
    v.put_view(path.clone(), roadmap()).unwrap();
    assert!(matches!(v.open(&path), Err(Error::MissingSnapshot { .. })));
    v.refresh(&Fixed(vec![]), &query(), 7).unwrap();
    assert_eq!(v.open(&path).unwrap(), "# demo\n");
}

#[test]
fn refresh_changes_etag() {
    let mut v = Vmd::new(MemStore::new());
    let path = p("r.md");
    v.put_view(path.clone(), roadmap()).unwrap();
    v.refresh(&Fixed(vec![row("a")]), &query(), 1).unwrap();
    let before = v.etag(&path).unwrap();
    v.refresh(&Fixed(vec![row("b")]), &query(), 2).unwrap();
    assert_ne!(before, v.etag(&path).unwrap());
}

#[test]
fn views_are_read_only_and_kinds_do_not_clash() {
    let mut v = Vmd::new(MemStore::new());
    let view = p("r.md");
    v.put_view(view.clone(), roadmap()).unwrap();
    assert!(matches!(
        v.write(&view, "x", None, 1),
        Err(Error::ReadOnly(_))
    ));
    let doc = p("d.md");
    v.write(&doc, "x", None, 1).unwrap();
    assert!(matches!(
        v.put_view(doc, roadmap()),
        Err(Error::KindClash(_))
    ));
}

#[test]
fn describe_reports_kind_and_freshness() {
    let mut v = Vmd::new(MemStore::new());
    let view = p("r.md");
    v.put_view(view.clone(), roadmap()).unwrap();
    let missing = BTreeMap::from([("cards".to_string(), QueryState::Missing)]);
    assert_eq!(
        v.describe(&view).unwrap(),
        Described::View { queries: missing }
    );
    v.refresh(&Fixed(vec![row("a")]), &query(), 42).unwrap();
    let ready = BTreeMap::from([("cards".to_string(), QueryState::Ready { observed_at: 42 })]);
    assert_eq!(
        v.describe(&view).unwrap(),
        Described::View { queries: ready }
    );
    let doc = p("d.md");
    let rev = v.write(&doc, "x", None, 1).unwrap();
    assert_eq!(v.describe(&doc).unwrap(), Described::Document { head: rev });
    assert!(matches!(v.describe(&p("nope.md")), Err(Error::NotFound(_))));
}

#[test]
fn bad_template_is_an_error_not_a_panic() {
    let mut v = Vmd::new(MemStore::new());
    let path = p("r.md");
    let mut def = roadmap();
    def.template = "{% for %}".into();
    v.put_view(path.clone(), def).unwrap();
    v.refresh(&Fixed(vec![]), &query(), 1).unwrap();
    assert!(matches!(v.open(&path), Err(Error::Template(_))));
}

#[test]
fn read_at_returns_the_revision_current_at_that_time() {
    use rusty_vmd::DocStore;
    let mut s = MemStore::new();
    let path = p("a.md");
    let r1 = s.write(&path, "one", None, 10).unwrap();
    s.write(&path, "two", Some(r1.id), 20).unwrap();
    assert_eq!(s.read(&path, Some(15)).unwrap(), "one");
    assert_eq!(s.read(&path, Some(20)).unwrap(), "two");
    assert!(matches!(s.read(&path, Some(5)), Err(Error::NotFound(_))));
    assert_eq!(s.history(&path).len(), 2);
}

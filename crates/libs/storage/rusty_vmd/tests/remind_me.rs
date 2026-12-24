use rusty_vmd::{sync_adr, AdrBundle, DocPath, Error, MemStore, Sync, Vmd};

const A: &str = "# ADR-0001: One\n\nStatus: Accepted\n\n## Decision\n\n{{ not }} <b>&amp;\n<!-- remind-me sha256:abc -->\n";
const INDEX: &str = "# ADRs\n\n| [ADR-0001](0001-one.md) |\n";

fn json(a: &str) -> String {
    let file = |n: &str, t: &str| {
        let mut o = rusty_json::Value::object();
        o.insert("name", n);
        o.insert("text", t);
        o
    };
    let mut list = rusty_json::Value::array();
    list.push(file("0001-one.md", a));
    list.push(file("README.md", INDEX));
    list.to_json_string()
}

fn vmd() -> Vmd<MemStore, MemStore> {
    Vmd::new(MemStore::new(), MemStore::new())
}

#[test]
fn reports_are_the_export_byte_for_byte() {
    let mut v = vmd();
    let out = sync_adr(&mut v, "p", |_| Ok(json(A)), 5).unwrap();
    assert_eq!(
        out,
        Sync::Fresh {
            files: 2,
            removed: 0
        }
    );
    assert_eq!(v.open("reports/adr/p/0001-one.md").unwrap(), A);
    assert_eq!(v.open("reports/adr/p/README.md").unwrap(), INDEX);
    let listed: Vec<_> = v
        .list()
        .unwrap()
        .into_iter()
        .map(|e| (e.path, e.read_only))
        .collect();
    assert_eq!(
        listed,
        [
            ("reports/adr/p/0001-one.md".into(), true),
            ("reports/adr/p/README.md".into(), true)
        ]
    );
}

#[test]
fn unreachable_serves_the_last_snapshot_marked_stale() {
    let mut v = vmd();
    sync_adr(&mut v, "p", |_| Ok(json(A)), 5).unwrap();
    let down = |_: &str| Err(Error::Io("connection refused".into()));
    let out = sync_adr(&mut v, "p", down, 9).unwrap();
    assert!(matches!(out, Sync::Stale { observed_at: 5, .. }));
    assert_eq!(v.open("reports/adr/p/0001-one.md").unwrap(), A);
}

#[test]
fn a_bad_export_is_stale_too_and_never_replaces_a_snapshot() {
    let mut v = vmd();
    sync_adr(&mut v, "p", |_| Ok(json(A)), 5).unwrap();
    let out = sync_adr(&mut v, "p", |_| Ok("{}".into()), 9).unwrap();
    assert!(matches!(out, Sync::Stale { observed_at: 5, .. }));
    assert_eq!(v.open("reports/adr/p/0001-one.md").unwrap(), A);
}

#[test]
fn unreachable_with_no_snapshot_is_the_error() {
    let mut v = vmd();
    let err = sync_adr(&mut v, "p", |_| Err(Error::Io("down".into())), 1).unwrap_err();
    assert_eq!(err, Error::Io("down".into()));
    assert!(v.list().unwrap().is_empty());
}

#[test]
fn a_new_export_replaces_the_text() {
    let mut v = vmd();
    sync_adr(&mut v, "p", |_| Ok(json(A)), 5).unwrap();
    sync_adr(&mut v, "p", |_| Ok(json("new\n")), 6).unwrap();
    assert_eq!(v.open("reports/adr/p/0001-one.md").unwrap(), "new\n");
}

#[test]
fn writes_under_reports_are_refused() {
    let mut v = vmd();
    sync_adr(&mut v, "p", |_| Ok(json(A)), 5).unwrap();
    assert!(matches!(
        DocPath::parse("reports/adr/p/0001-one.md"),
        Err(Error::Reserved(_))
    ));
}

#[test]
fn projects_do_not_share_snapshots() {
    let mut v = vmd();
    sync_adr(&mut v, "p", |_| Ok(json(A)), 5).unwrap();
    sync_adr(&mut v, "q", |_| Ok(json("q\n")), 6).unwrap();
    assert_eq!(v.open("reports/adr/p/0001-one.md").unwrap(), A);
    assert_eq!(v.open("reports/adr/q/0001-one.md").unwrap(), "q\n");
}

#[test]
fn rejects_a_malformed_bundle() {
    for bad in ["[1]", "{}", "[{\"name\":\"a\"}]", "nope"] {
        assert!(
            matches!(AdrBundle::parse("p", bad), Err(Error::Source(_))),
            "{bad}"
        );
    }
}

fn bundle(files: &[(&str, &str)]) -> String {
    let mut list = rusty_json::Value::array();
    for (n, t) in files {
        let mut o = rusty_json::Value::object();
        o.insert("name", *n);
        o.insert("text", *t);
        list.push(o);
    }
    list.to_json_string()
}

fn snapshot_state(v: &Vmd<MemStore, MemStore>) -> Vec<(String, String, rusty_vmd::Described)> {
    v.list()
        .unwrap()
        .into_iter()
        .map(|e| {
            (
                e.path.clone(),
                v.open(&e.path).unwrap(),
                v.describe(&e.path).unwrap(),
            )
        })
        .collect()
}

#[test]
fn an_invalid_later_name_changes_no_earlier_snapshot() {
    let mut v = vmd();
    sync_adr(&mut v, "p", |_| Ok(json(A)), 5).unwrap();
    let before = snapshot_state(&v);
    let bad = bundle(&[("0001-one.md", "changed\n"), ("../x.md", "x\n")]);
    let out = sync_adr(&mut v, "p", |_| Ok(bad), 9).unwrap();
    assert!(matches!(out, Sync::Stale { observed_at: 5, .. }));
    assert_eq!(snapshot_state(&v), before);
}

#[test]
fn duplicate_names_are_refused_before_any_write() {
    let mut v = vmd();
    sync_adr(&mut v, "p", |_| Ok(json(A)), 5).unwrap();
    let before = snapshot_state(&v);
    let dup = bundle(&[("0001-one.md", "changed\n"), ("0001-one.md", "other\n")]);
    let out = sync_adr(&mut v, "p", |_| Ok(dup.clone()), 9).unwrap();
    assert!(matches!(&out, Sync::Stale { why, .. } if why.contains("twice")));
    assert_eq!(snapshot_state(&v), before);
    let err = sync_adr(&mut vmd(), "p", |_| Ok(dup), 9).unwrap_err();
    assert!(matches!(err, Error::Source(_)));
}

#[test]
fn a_file_that_is_also_a_directory_changes_no_snapshot() {
    let mut v = vmd();
    sync_adr(&mut v, "p", |_| Ok(json(A)), 5).unwrap();
    let before = snapshot_state(&v);
    let nested = bundle(&[
        ("0001-one.md", "changed\n"),
        ("0001-one.md/child.md", "x\n"),
    ]);
    let out = sync_adr(&mut v, "p", |_| Ok(nested), 9).unwrap();
    assert!(matches!(&out, Sync::Stale { observed_at: 5, .. }));
    assert_eq!(snapshot_state(&v), before);
}

#[test]
fn a_file_removed_upstream_leaves_the_reports_and_the_listing() {
    let mut v = vmd();
    sync_adr(&mut v, "p", |_| Ok(json(A)), 1).unwrap();
    sync_adr(&mut v, "q", |_| Ok(json(A)), 1).unwrap();
    let only_index = bundle(&[("README.md", INDEX)]);
    let out = sync_adr(&mut v, "p", |_| Ok(only_index), 2).unwrap();
    assert_eq!(
        out,
        Sync::Fresh {
            files: 1,
            removed: 1
        }
    );
    assert!(v.open("reports/adr/p/0001-one.md").is_err());
    assert_eq!(v.open("reports/adr/p/README.md").unwrap(), INDEX);
    // Another project, with a name that shares the prefix text, is untouched.
    assert_eq!(v.open("reports/adr/q/0001-one.md").unwrap(), A);
}

#[test]
fn a_failed_sync_removes_nothing() {
    let mut v = vmd();
    sync_adr(&mut v, "p", |_| Ok(json(A)), 1).unwrap();
    let out = sync_adr(&mut v, "p", |_| Ok("[]garbage".into()), 2).unwrap();
    assert!(matches!(out, Sync::Stale { .. }));
    assert_eq!(v.open("reports/adr/p/0001-one.md").unwrap(), A);
}

#[test]
fn a_nested_project_is_not_the_parents_and_a_bad_name_is_refused() {
    let mut v = vmd();
    sync_adr(&mut v, "p", |_| Ok(json(A)), 1).unwrap();
    for bad in ["p/sub", "", "p/"] {
        let err = sync_adr(&mut v, bad, |_| Ok(json(A)), 2).unwrap_err();
        assert!(matches!(err, Error::Source(_)), "{bad:?}");
    }
    assert_eq!(v.open("reports/adr/p/0001-one.md").unwrap(), A);
    assert_eq!(v.list().unwrap().len(), 2);
}

/// A store whose removal fails, counting the calls: the removal is one step.
struct FailingRemoval {
    inner: MemStore,
    calls: usize,
}

impl rusty_vmd::ReportStore for FailingRemoval {
    fn put_report(&mut self, r: rusty_vmd::Report) -> Result<(), Error> {
        self.inner.put_report(r)
    }
    fn remove_reports(&mut self, _: &[rusty_vmd::ReportPath]) -> Result<usize, Error> {
        self.calls += 1;
        Err(Error::Io("disk full".into()))
    }
    fn report(&self, p: &rusty_vmd::ReportPath) -> Result<Option<rusty_vmd::Report>, Error> {
        self.inner.report(p)
    }
    fn reports(&self) -> Result<Vec<rusty_vmd::ReportPath>, Error> {
        self.inner.reports()
    }
    fn snapshot(&self, k: &str) -> Result<Option<rusty_vmd::Snapshot>, Error> {
        self.inner.snapshot(k)
    }
    fn put_snapshot(&mut self, k: &str, s: rusty_vmd::Snapshot) -> Result<(), Error> {
        self.inner.put_snapshot(k, s)
    }
}

#[test]
fn removals_are_requested_in_one_step_so_a_failure_keeps_every_report() {
    let reports = FailingRemoval {
        inner: MemStore::new(),
        calls: 0,
    };
    let mut v = Vmd::new(MemStore::new(), reports);
    sync_adr(&mut v, "p", |_| Ok(json(A)), 1).unwrap();
    let none = bundle(&[]);
    let err = sync_adr(&mut v, "p", |_| Ok(none), 2).unwrap_err();
    assert!(matches!(err, Error::Io(_)));
    assert_eq!(v.list().unwrap().len(), 2, "nothing was removed");
}

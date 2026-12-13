use rusty_vmd::{Change, ChangeKind, Differ, DocPath, DocStore, Error, MemStore, RevId};

fn p(s: &str) -> DocPath {
    DocPath::parse(s).unwrap()
}

fn ch(path: &str, kind: ChangeKind, rev: Option<u64>) -> Change {
    Change {
        path: p(path),
        kind,
        rev: rev.map(RevId),
    }
}

#[test]
fn unprimed_reports_everything_created_sorted() {
    let mut s = MemStore::new();
    s.write(&p("b.md"), "b", None, 1).unwrap();
    s.write(&p("a.md"), "a", None, 1).unwrap();
    let got = Differ::new().poll(&s).unwrap();
    assert_eq!(
        got,
        [
            ch("a.md", ChangeKind::Created, Some(1)),
            ch("b.md", ChangeKind::Created, Some(1))
        ]
    );
}

#[test]
fn primed_reports_only_later_changes() {
    let mut s = MemStore::new();
    s.write(&p("a.md"), "a", None, 1).unwrap();
    let mut d = Differ::primed(&s).unwrap();
    assert!(d.poll(&s).unwrap().is_empty());
    s.write(&p("a.md"), "a2", Some(RevId(1)), 2).unwrap();
    s.write(&p("n/c.md"), "c", None, 2).unwrap();
    let got = d.poll(&s).unwrap();
    assert_eq!(
        got,
        [
            ch("a.md", ChangeKind::Updated, Some(2)),
            ch("n/c.md", ChangeKind::Created, Some(1))
        ]
    );
    assert!(d.poll(&s).unwrap().is_empty());
}

#[test]
fn removed_path_is_reported_once() {
    let mut s = MemStore::new();
    s.write(&p("a.md"), "a", None, 1).unwrap();
    let mut d = Differ::primed(&s).unwrap();
    let empty = MemStore::new();
    assert_eq!(
        d.poll(&empty).unwrap(),
        [ch("a.md", ChangeKind::Removed, None)]
    );
    assert!(d.poll(&empty).unwrap().is_empty());
}

/// Lists `a.md` but fails to read it, as a file vanishing mid-poll would.
struct Flaky(Error);
impl DocStore for Flaky {
    fn list(&self, _: &str) -> Result<Vec<DocPath>, Error> {
        Ok(vec![p("a.md")])
    }
    fn read(&self, _: &DocPath, _: Option<u64>) -> Result<rusty_vmd::Document, Error> {
        Err(self.0.clone())
    }
    fn write(
        &mut self,
        _: &DocPath,
        _: &str,
        _: Option<RevId>,
        _: u64,
    ) -> Result<rusty_vmd::Rev, Error> {
        Err(Error::Unsupported("write"))
    }
    fn history(&self, _: &DocPath) -> Result<Vec<rusty_vmd::Rev>, Error> {
        Ok(vec![])
    }
}

#[test]
fn vanished_between_list_and_read_is_skipped() {
    let got = Differ::new()
        .poll(&Flaky(Error::NotFound("a.md".into())))
        .unwrap();
    assert!(got.is_empty());
}

#[test]
fn io_error_propagates_and_keeps_baseline() {
    let mut s = MemStore::new();
    s.write(&p("a.md"), "a", None, 1).unwrap();
    let mut d = Differ::primed(&s).unwrap();
    assert_eq!(
        d.poll(&Flaky(Error::Io("disk".into()))),
        Err(Error::Io("disk".into()))
    );
    assert!(d.poll(&s).unwrap().is_empty());
}

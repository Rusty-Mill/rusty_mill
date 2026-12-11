use rusty_vmd::{copy_documents, DocPath, DocStore, Error, MemStore};

fn p(s: &str) -> DocPath {
    DocPath::parse(s).unwrap()
}

fn store(docs: &[(&str, &str)]) -> MemStore {
    let mut s = MemStore::new();
    for (path, body) in docs {
        s.write(&p(path), body, None, 1).unwrap();
    }
    s
}

#[test]
fn copies_heads_and_reports_what_it_did() {
    let mut from = store(&[("a.md", "old"), ("notes/b.md", "b")]);
    let base = from.read(&p("a.md"), None).unwrap().rev.id;
    from.write(&p("a.md"), "new", Some(base), 2).unwrap();
    let mut to = store(&[("notes/b.md", "b"), ("mine.md", "keep")]);

    let done = copy_documents(&from, &mut to, 9).unwrap();

    assert_eq!(done.copied, [p("a.md")]);
    assert_eq!(done.unchanged, [p("notes/b.md")]);
    let a = to.read(&p("a.md"), None).unwrap();
    assert_eq!((a.body.as_str(), a.rev.at), ("new", 9));
    assert_eq!(to.history(&p("a.md")).unwrap().len(), 1);
    assert_eq!(to.read(&p("mine.md"), None).unwrap().body, "keep");
}

#[test]
fn a_rerun_writes_nothing() {
    let from = store(&[("a.md", "a")]);
    let mut to = MemStore::new();
    copy_documents(&from, &mut to, 1).unwrap();

    let again = copy_documents(&from, &mut to, 2).unwrap();

    assert!(again.copied.is_empty());
    assert_eq!(again.unchanged, [p("a.md")]);
    assert_eq!(to.history(&p("a.md")).unwrap().len(), 1);
}

#[test]
fn a_differing_destination_stops_everything_before_any_write() {
    // `a.md` sorts first and would be copied, but `b.md` differs.
    let from = store(&[("a.md", "a"), ("b.md", "theirs")]);
    let mut to = store(&[("b.md", "mine")]);

    let err = copy_documents(&from, &mut to, 2).unwrap_err();

    assert!(matches!(err, Error::Conflict { ref path, base: None, .. } if path == "b.md"));
    assert_eq!(to.list("").unwrap(), [p("b.md")]);
    assert_eq!(to.read(&p("b.md"), None).unwrap().body, "mine");
}

#[test]
fn a_file_directory_clash_stops_everything_before_any_write() {
    let from = store(&[("a.md", "a"), ("x/y.md", "y")]);
    let mut to = store(&[("x", "a file")]);

    let err = copy_documents(&from, &mut to, 2).unwrap_err();

    assert!(matches!(err, Error::PathConflict { ref path, .. } if path == "x/y.md"));
    assert_eq!(to.list("").unwrap(), [p("x")]);
}

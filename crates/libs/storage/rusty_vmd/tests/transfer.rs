use rusty_vmd::{
    copy_documents, DocPath, DocStore, Document, Error, MemStore, PathAliases, Rev, RevId, Ts,
};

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

/// A disposable case-insensitive destination: a lookup finds any spelling.
/// `declared` is whether its alias rule admits that.
struct Folding {
    store: MemStore,
    declared: bool,
}

impl Folding {
    fn new(docs: &[(&str, &str)]) -> Self {
        Self {
            store: store(docs),
            declared: true,
        }
    }

    fn resolve(&self, path: &DocPath) -> Result<DocPath, Error> {
        let same = |e: &DocPath| e.as_str().eq_ignore_ascii_case(path.as_str());
        let found = self.store.list("")?.into_iter().find(same);
        Ok(found.unwrap_or_else(|| path.clone()))
    }
}

impl PathAliases for Folding {
    fn alias_key(&self, path: &str) -> String {
        if self.declared {
            path.to_ascii_lowercase()
        } else {
            path.to_owned()
        }
    }
}

impl DocStore for Folding {
    fn list(&self, prefix: &str) -> Result<Vec<DocPath>, Error> {
        self.store.list(prefix)
    }
    fn read(&self, path: &DocPath, ts: Option<Ts>) -> Result<Document, Error> {
        let mut doc = self.store.read(&self.resolve(path)?, ts)?;
        doc.path = path.clone();
        Ok(doc)
    }
    fn write(
        &mut self,
        path: &DocPath,
        body: &str,
        base: Option<RevId>,
        now: Ts,
    ) -> Result<Rev, Error> {
        let path = self.resolve(path)?;
        self.store.write(&path, body, base, now)
    }
    fn history(&self, path: &DocPath) -> Result<Vec<Rev>, Error> {
        self.store.history(&self.resolve(path)?)
    }
}

fn assert_alias(from: &MemStore, to: &mut Folding) {
    let before = to.list("").unwrap();
    let err = copy_documents(from, to, 2).unwrap_err();
    assert!(matches!(err, Error::PathAlias { .. }), "{err}");
    assert_eq!(to.list("").unwrap(), before);
}

#[test]
fn aliased_source_names_are_refused_before_any_write() {
    let from = store(&[("Memo.md", "same"), ("a.md", "a"), ("memo.md", "same")]);
    assert_alias(&from, &mut Folding::new(&[]));
}

#[test]
fn a_same_body_retry_does_not_count_one_entry_twice() {
    let from = store(&[("Memo.md", "same"), ("memo.md", "same")]);
    assert_alias(&from, &mut Folding::new(&[("memo.md", "same")]));
}

#[test]
fn an_entry_under_another_name_is_not_unchanged() {
    let from = store(&[("Memo.md", "same")]);
    assert_alias(&from, &mut Folding::new(&[("memo.md", "same")]));

    let mut silent = Folding::new(&[("memo.md", "same")]);
    silent.declared = false;
    assert_alias(&from, &mut silent);
}

#[test]
fn aliased_directories_and_file_directory_pairs_are_refused() {
    let from = store(&[("Notes/a.md", "a"), ("notes/b.md", "b")]);
    assert_alias(&from, &mut Folding::new(&[]));

    let from = store(&[("X", "file"), ("x/y.md", "y")]);
    let mut to = Folding::new(&[]);
    let err = copy_documents(&from, &mut to, 2).unwrap_err();
    assert!(matches!(err, Error::PathConflict { .. }), "{err}");
    assert!(to.list("").unwrap().is_empty());
}

#[test]
fn a_destination_that_tells_names_apart_keeps_both() {
    let from = store(&[("Memo.md", "same"), ("memo.md", "same")]);
    let mut to = MemStore::new();
    let done = copy_documents(&from, &mut to, 2).unwrap();
    assert_eq!(done.copied, [p("Memo.md"), p("memo.md")]);
}

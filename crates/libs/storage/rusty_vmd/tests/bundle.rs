use rusty_vmd::{stamp, Bundle, DocPath, DocStore, Error, MemStore, Move, Rev, RevId, Ts};

fn p(s: &str) -> DocPath {
    DocPath::parse(s).unwrap()
}

fn put(s: &mut MemStore, path: &str, body: &str) {
    let base = s.read(&p(path), None).ok().map(|d| d.rev.id);
    s.write(&p(path), body, base, 1).unwrap();
}

fn store() -> MemStore {
    let mut s = MemStore::new();
    put(&mut s, "a.md", "one");
    put(&mut s, "a.md", "two");
    put(&mut s, "notes/b.md", "multi\nline\n\nbody ");
    s
}

#[test]
fn text_round_trips_and_needs_no_store() {
    let b = Bundle::export(&store()).unwrap();
    let back = Bundle::parse(&b.to_text()).unwrap();
    assert_eq!(back, b);
    assert_eq!(back.docs[0].lineage.len(), 2);
}

#[test]
fn empty_store_and_unicode_bodies_round_trip() {
    let b = Bundle::export(&MemStore::new()).unwrap();
    assert_eq!(Bundle::parse(&b.to_text()).unwrap(), b);
    let mut s = MemStore::new();
    put(&mut s, "é.md", "héllo ✓");
    let b = Bundle::export(&s).unwrap();
    assert_eq!(Bundle::parse(&b.to_text()).unwrap(), b);
}

#[test]
fn tampering_and_truncation_are_refused() {
    let t = Bundle::export(&store()).unwrap().to_text();
    let bad = [
        t.replace("two", "twO"),
        t[..t.len() - 5].to_owned(),
        t.replace("vmd-bundle 1", "x"),
    ];
    for text in bad {
        assert!(
            matches!(Bundle::parse(&text), Err(Error::Bundle(_))),
            "{text}"
        );
    }
}

#[test]
fn stamp_detects_a_stale_bundle() {
    let mut s = store();
    let b = Bundle::export(&s).unwrap();
    assert!(b.is_current(&s).unwrap());
    assert_eq!(b.stamp, stamp(&s).unwrap());
    put(&mut s, "a.md", "three");
    assert!(!b.is_current(&s).unwrap());
}

#[test]
fn import_creates_then_is_a_no_op() {
    let b = Bundle::export(&store()).unwrap();
    let mut to = MemStore::new();
    let first = b.import(&mut to, 5).unwrap();
    assert_eq!(first.created, [p("a.md"), p("notes/b.md")]);
    assert!(b.is_current(&to).unwrap());
    let again = b.import(&mut to, 6).unwrap();
    assert_eq!(again.unchanged.len(), 2);
    assert!(again.created.is_empty() && again.advanced.is_empty());
}

#[test]
fn import_fast_forwards_an_older_copy() {
    let mut src = store();
    let mut to = MemStore::new();
    Bundle::export(&src).unwrap().import(&mut to, 1).unwrap();
    put(&mut src, "a.md", "three");
    let done = Bundle::export(&src).unwrap().import(&mut to, 2).unwrap();
    assert_eq!(done.advanced, [p("a.md")]);
    assert_eq!(to.read(&p("a.md"), None).unwrap().body, "three");
}

#[test]
fn import_refuses_divergence_and_writes_nothing() {
    let src = store();
    let mut to = MemStore::new();
    Bundle::export(&src).unwrap().import(&mut to, 1).unwrap();
    put(&mut to, "a.md", "mine");
    let mut newer = src.clone();
    put(&mut newer, "notes/b.md", "changed");
    put(&mut newer, "a.md", "theirs");
    let err = Bundle::export(&newer)
        .unwrap()
        .import(&mut to, 2)
        .unwrap_err();
    assert_eq!(err, Error::Diverged("a.md".into()));
    assert_eq!(
        to.read(&p("notes/b.md"), None).unwrap().body,
        "multi\nline\n\nbody "
    );
    // an older bundle than the destination is refused too
    let old = Bundle::export(&src).unwrap();
    assert!(matches!(old.import(&mut to, 3), Err(Error::Diverged(_))));
}

/// A store whose `history` is empty, as the port allows.
struct NoHistory(MemStore);

impl DocStore for NoHistory {
    fn list(&self, prefix: &str) -> Result<Vec<DocPath>, Error> {
        self.0.list(prefix)
    }
    fn read(&self, path: &DocPath, ts: Option<Ts>) -> Result<rusty_vmd::Document, Error> {
        self.0.read(path, ts)
    }
    fn write(
        &mut self,
        path: &DocPath,
        body: &str,
        base: Option<RevId>,
        now: Ts,
    ) -> Result<Rev, Error> {
        self.0.write(path, body, base, now)
    }
    fn history(&self, _: &DocPath) -> Result<Vec<Rev>, Error> {
        Ok(Vec::new())
    }
    fn move_all(&mut self, _: &[Move], _: Ts) -> Result<Vec<Rev>, Error> {
        Err(Error::Unsupported("move"))
    }
}

#[test]
fn a_store_without_history_exports_a_valid_bundle() {
    let s = NoHistory(store());
    let b = Bundle::export(&s).unwrap();
    assert_eq!(Bundle::parse(&b.to_text()).unwrap(), b);
    assert!(b.is_current(&s).unwrap());
}

#[test]
fn edited_ancestor_hashes_are_refused() {
    let b = Bundle::export(&store()).unwrap();
    let old = &b.docs[0].lineage[0];
    let text = b.to_text().replace(old.as_str(), &"0".repeat(64));
    assert!(matches!(Bundle::parse(&text), Err(Error::Bundle(_))));
}

#[test]
fn duplicate_paths_are_refused_and_nothing_is_written() {
    let mut b = Bundle::export(&store()).unwrap();
    b.docs.push(b.docs[0].clone());
    let mut to = MemStore::new();
    assert!(matches!(b.import(&mut to, 1), Err(Error::Bundle(_))));
    assert!(to.list("").unwrap().is_empty());
    let text = b.to_text();
    assert!(matches!(Bundle::parse(&text), Err(Error::Bundle(_))));
}

#[test]
fn a_path_the_text_cannot_carry_is_refused_at_export() {
    let mut s = MemStore::new();
    put(&mut s, "a\nb.md", "x");
    assert!(matches!(Bundle::export(&s), Err(Error::BadPath(_))));
}

#[test]
fn import_refuses_an_edited_in_memory_lineage() {
    let src = store();
    let mut to = MemStore::new();
    Bundle::export(&src).unwrap().import(&mut to, 1).unwrap();
    put(&mut to, "a.md", "mine");
    let mine = to.read(&p("a.md"), None).unwrap().rev.hash;
    let mut b = Bundle::export(&src).unwrap();
    put(&mut to, "notes/b.md", "also mine");
    b.docs[0].lineage[0] = mine; // forge an ancestor that matches the destination head
    assert!(matches!(b.import(&mut to, 2), Err(Error::Bundle(_))));
    assert_eq!(to.read(&p("a.md"), None).unwrap().body, "mine");
}

#[test]
fn import_preflights_file_folder_clashes() {
    let mut src = MemStore::new();
    put(&mut src, "a.md", "a");
    put(&mut src, "z/child.md", "c");
    let b = Bundle::export(&src).unwrap();
    let mut to = MemStore::new();
    put(&mut to, "z", "a file where a folder is needed");
    assert!(matches!(
        b.import(&mut to, 1),
        Err(Error::PathConflict { .. })
    ));
    assert_eq!(to.list("").unwrap(), [p("z")]);
    let mut to = MemStore::new();
    put(&mut to, "a.md/x", "a folder where a file is needed");
    assert!(matches!(
        b.import(&mut to, 1),
        Err(Error::PathConflict { .. })
    ));
    assert_eq!(to.list("").unwrap().len(), 1);
}

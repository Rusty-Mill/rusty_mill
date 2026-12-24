use rusty_vmd::{stamp, Bundle, DocPath, DocStore, Error, MemStore};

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

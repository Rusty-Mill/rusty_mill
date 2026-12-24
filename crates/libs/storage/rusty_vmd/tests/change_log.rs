use rusty_vmd::{
    BadCursor, ChangeKind, ChangeLog, Differ, DocPath, DocStore, MemStore, RevId, Seq,
};

fn p(s: &str) -> DocPath {
    DocPath::parse(s).unwrap()
}

fn replay<T: Clone>(log: &ChangeLog<T>, cursor: Seq) -> Vec<(u64, T)> {
    log.since(cursor)
        .unwrap()
        .map(|(s, t)| (s.0, t.clone()))
        .collect()
}

#[test]
fn entries_are_numbered_from_one_and_replay_from_a_cursor() {
    let mut log = ChangeLog::new(10);
    assert_eq!(log.head(), Seq(0));
    log.append(["a", "b", "c"]);
    assert_eq!(log.head(), Seq(3));
    assert_eq!(replay(&log, Seq(0)), [(1, "a"), (2, "b"), (3, "c")]);
    assert_eq!(replay(&log, Seq(2)), [(3, "c")]);
    assert!(replay(&log, Seq(3)).is_empty());
}

#[test]
fn retention_compacts_oldest_and_a_lagging_cursor_is_refused() {
    let mut log = ChangeLog::new(2);
    log.append(["a", "b", "c", "d"]);
    assert_eq!(log.head(), Seq(4));
    assert_eq!(replay(&log, Seq(2)), [(3, "c"), (4, "d")]);
    assert!(matches!(
        log.since(Seq(1)),
        Err(BadCursor::Compacted { through: Seq(2) })
    ));
    assert!(matches!(
        log.since(Seq(9)),
        Err(BadCursor::Ahead { head: Seq(4) })
    ));
}

#[test]
fn explicit_compaction_is_clamped_and_keeps_numbers() {
    let mut log = ChangeLog::new(10);
    log.append(["a", "b"]);
    log.compact_through(Seq(1));
    assert_eq!(replay(&log, Seq(1)), [(2, "b")]);
    log.compact_through(Seq(99));
    log.append(["c"]);
    assert_eq!(replay(&log, Seq(2)), [(3, "c")]);
}

#[test]
fn differ_logs_what_it_reports_and_a_second_consumer_replays_it() {
    let mut s = MemStore::new();
    s.write(&p("a.md"), "a", None, 1).unwrap();
    let mut d = Differ::primed(&s).unwrap();
    let after_prime = d.doc_log().head();
    s.write(&p("a.md"), "a2", Some(RevId(1)), 2).unwrap();
    s.write(&p("b.md"), "b", None, 2).unwrap();
    let polled = d.poll(&s).unwrap();
    let replayed: Vec<_> = d
        .doc_log()
        .since(after_prime)
        .unwrap()
        .map(|(_, c)| c.clone())
        .collect();
    assert_eq!(replayed, polled);
    assert_eq!(replayed[0].kind, ChangeKind::Updated);
    // An empty poll appends nothing.
    d.poll(&s).unwrap();
    assert_eq!(d.doc_log().head(), Seq(after_prime.0 + 2));
}

#[test]
fn differ_retention_bounds_its_log() {
    let mut s = MemStore::new();
    for n in 0..5 {
        s.write(&p(&format!("{n}.md")), "x", None, 1).unwrap();
    }
    let mut d = Differ::with_retention(2);
    d.poll(&s).unwrap();
    assert_eq!(d.doc_log().head(), Seq(5));
    assert!(matches!(
        d.doc_log().since(Seq(0)),
        Err(BadCursor::Compacted { through: Seq(3) })
    ));
}

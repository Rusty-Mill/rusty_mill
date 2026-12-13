use doc_view_app::{ArtifactId, DocRef, Library, MAX_RECENT};

fn doc(n: usize) -> DocRef {
    DocRef::Live(ArtifactId::Short(format!("{n:022}")))
}

#[test]
fn opening_adds_then_reorders_newest_first() {
    let lib = Library::default()
        .opened(&doc(1), "One", 10)
        .opened(&doc(2), "Two", 20);
    let order: Vec<_> = lib.entries().iter().map(|e| e.title.as_str()).collect();
    assert_eq!(order, ["Two", "One"]);
    let lib = lib.opened(&doc(1), "", 30);
    assert_eq!(
        lib.entries()[0].title,
        "One",
        "blank title keeps the old one"
    );
    assert_eq!(lib.entries().len(), 2);
}

#[test]
fn updates_are_immutable() {
    let a = Library::default().opened(&doc(1), "One", 1);
    let b = a.opened(&doc(2), "Two", 2);
    assert_eq!(a.entries().len(), 1);
    assert_eq!(b.entries().len(), 2);
}

#[test]
fn blank_and_long_titles() {
    let lib = Library::default()
        .opened(&doc(1), "  \n", 1)
        .opened(&doc(2), &"x".repeat(500), 2);
    let by = |d: &DocRef| {
        lib.entries()
            .iter()
            .find(|e| &e.doc == d)
            .map(|e| e.title.clone())
    };
    assert_eq!(by(&doc(1)), Some(doc(1).key()));
    assert_eq!(by(&doc(2)).map(|t| t.chars().count()), Some(200));
}

#[test]
fn pinned_sort_first_and_survive_reopen() {
    let lib = Library::default()
        .opened(&doc(1), "Old", 1)
        .opened(&doc(2), "New", 2);
    let lib = lib.pin(&doc(1), true).expect("known");
    assert_eq!(lib.entries()[0].title, "Old");
    let lib = lib.opened(&doc(1), "Old", 99);
    assert!(lib.entries()[0].pinned);
    let lib = lib.pin(&doc(1), false).expect("known");
    assert_eq!(lib.entries()[0].title, "Old", "unpinned but newest");
}

#[test]
fn pin_and_remove_unknown_fail() {
    let lib = Library::default().opened(&doc(1), "One", 1);
    assert!(lib.pin(&doc(2), true).is_err());
    assert!(lib.remove(&doc(2)).is_err());
    assert!(Library::default().remove(&doc(1)).is_err());
}

#[test]
fn remove_works_for_pinned_too() {
    let lib = Library::default()
        .opened(&doc(1), "One", 1)
        .pin(&doc(1), true)
        .expect("known");
    assert!(lib.remove(&doc(1)).expect("known").entries().is_empty());
}

#[test]
fn recents_are_capped_but_pinned_never_evicted() {
    let mut lib = Library::default()
        .opened(&doc(0), "Pinned", 0)
        .pin(&doc(0), true)
        .expect("known");
    for n in 1..=MAX_RECENT + 5 {
        lib = lib.opened(&doc(n), "r", n as u64);
    }
    assert_eq!(lib.entries().len(), MAX_RECENT + 1);
    assert!(lib.entries()[0].pinned);
    let oldest_kept = lib.entries().last().map(|e| e.last_opened);
    assert_eq!(oldest_kept, Some(6), "the five oldest recents were dropped");
}

#[test]
fn json_round_trip_and_normalizing_load() {
    let lib = Library::default()
        .opened(&doc(1), "One", 5)
        .pin(&doc(1), true)
        .expect("known");
    let json = serde_json::to_string(&lib).expect("ser");
    let back: Library = serde_json::from_str(&json).expect("de");
    assert_eq!(back, lib);

    let id = doc(7).key();
    let dup = format!(
        r#"[{{"doc":{{"Live":"{id}"}},"title":"A","pinned":true,"last_opened":1}},
            {{"doc":{{"Live":"{id}"}},"title":"B","pinned":false,"last_opened":9}}]"#
    );
    let merged: Library = serde_json::from_str(&dup).expect("de");
    assert_eq!(merged.entries().len(), 1);
    assert_eq!(merged.entries()[0].title, "B");
    assert!(merged.entries()[0].pinned, "pin from either copy wins");
}

#[test]
fn corrupt_ids_are_refused_on_load() {
    let bad = r#"[{"doc":{"Live":"not-an-id"},"title":"x","pinned":false,"last_opened":1}]"#;
    assert!(serde_json::from_str::<Library>(bad).is_err());
}

#[test]
fn retitled_keeps_order_and_time_and_never_re_adds() {
    let lib = Library::default()
        .opened(&doc(1), "Old", 1)
        .opened(&doc(2), "Two", 2);
    let lib = lib.retitled(&doc(1), "New").expect("known");
    let first_opened = lib
        .entries()
        .iter()
        .find(|e| e.doc == doc(1))
        .map(|e| e.last_opened);
    assert_eq!(first_opened, Some(1), "time untouched");
    assert_eq!(lib.entries()[0].title, "Two", "order untouched");
    assert_eq!(lib.entries()[1].title, "New");
    assert_eq!(
        lib.retitled(&doc(1), "  ").expect("known").entries()[1].title,
        "New",
        "blank keeps the title"
    );
    let gone = lib.remove(&doc(1)).expect("known");
    assert!(gone.retitled(&doc(1), "Back").is_err());
    assert_eq!(gone.entries().len(), 1);
}

#[test]
fn open_flag_round_trips_and_old_files_read_as_closed() {
    let lib = Library::default()
        .opened(&doc(1), "One", 1)
        .opened(&doc(2), "Two", 2);
    assert!(lib.open_docs().is_empty());
    let lib = lib.set_open(&doc(1), true).expect("known");
    assert_eq!(lib.open_docs(), vec![doc(1)]);
    assert_eq!(lib.entries()[0].last_opened, 2, "order and time untouched");
    let back: Library =
        serde_json::from_str(&serde_json::to_string(&lib).expect("ser")).expect("de");
    assert_eq!(back.open_docs(), vec![doc(1)]);
    assert!(lib.set_open(&doc(9), true).is_err());

    let old = format!(
        r#"[{{"doc":{{"Live":"{}"}},"title":"x","pinned":false,"last_opened":1}}]"#,
        doc(3).key()
    );
    let old: Library = serde_json::from_str(&old).expect("de");
    assert!(old.open_docs().is_empty());
}

#[test]
fn an_open_window_survives_the_recent_cap_across_a_save() {
    let old = Library::default()
        .opened(&doc(0), "Old", 1)
        .set_open(&doc(0), true)
        .unwrap();
    let mut lib = old;
    for n in 1..=MAX_RECENT + 5 {
        lib = lib.opened(&doc(n), "N", 10 + n as u64);
    }
    let reloaded: Library = serde_json::from_str(&serde_json::to_string(&lib).unwrap()).unwrap();
    assert_eq!(reloaded.open_docs(), vec![doc(0)]);
    let closed = reloaded
        .entries()
        .iter()
        .filter(|e| !e.open && !e.pinned)
        .count();
    assert_eq!(closed, MAX_RECENT, "closed cap still applies");
    let after = reloaded
        .set_open(&doc(0), false)
        .unwrap()
        .opened(&doc(999), "X", 999);
    assert!(
        after.entries().iter().all(|e| e.doc != doc(0)),
        "closed old entry is evicted"
    );
    let removed = reloaded.remove(&doc(0)).unwrap();
    assert!(
        removed.open_docs().is_empty(),
        "explicit removal still works"
    );
}

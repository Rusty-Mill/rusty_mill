//! Delete and move (D1110), held the same by the memory and SQLite stores.

use rusty_vmd::{DocPath, DocStore, Error, MemStore, Move, RevId};
use rusty_vmd_sqlite::SqliteStore;

fn path(p: &str) -> DocPath {
    DocPath::parse(p).expect("test path")
}

/// Runs `check` on each store that can delete.
fn on_both(check: impl Fn(&mut dyn DocStore)) {
    check(&mut MemStore::new());
    check(&mut SqliteStore::open_in_memory().expect("sqlite"));
}

fn put(store: &mut dyn DocStore, p: &str, body: &str) -> RevId {
    store.write(&path(p), body, None, 1).expect("write").id
}

fn listed(store: &dyn DocStore) -> Vec<String> {
    let paths = store.list("").expect("list");
    paths.iter().map(ToString::to_string).collect()
}

fn body(store: &dyn DocStore, p: &str) -> Option<String> {
    store.read(&path(p), None).ok().map(|d| d.body)
}

fn moving(from: &str, from_base: RevId, to: &str, to_base: Option<RevId>) -> Move {
    Move {
        from: path(from),
        from_base,
        to: path(to),
        to_base,
    }
}

#[test]
fn a_deleted_document_is_gone_but_its_history_stays() {
    on_both(|store| {
        let first = put(store, "a", "kept");
        let stale = store.delete(&path("a"), RevId(9), 2);
        assert!(matches!(stale, Err(Error::Conflict { .. })), "{stale:?}");
        store.delete(&path("a"), first, 2).expect("delete");
        assert_eq!(body(store, "a"), None);
        assert!(listed(store).is_empty());
        let again = store.delete(&path("a"), first, 3);
        assert!(matches!(again, Err(Error::NotFound(_))), "{again:?}");
        // Recoverable: the revision before the deletion is still there.
        assert_eq!(store.history(&path("a")).expect("history").len(), 2);
        assert_eq!(store.read(&path("a"), Some(1)).expect("old").body, "kept");
        assert!(store.read(&path("a"), Some(2)).is_err());

        // A writer based on the old revision is refused; a new file is not.
        let old = store.write(&path("a"), "x", Some(first), 4);
        assert!(matches!(old, Err(Error::Conflict { .. })), "{old:?}");
        let new = store.write(&path("a"), "new", None, 4).expect("create");
        assert_eq!(new.id, RevId(3), "the numbers go on");

        // A deleted file no longer stands in a directory's way.
        store.delete(&path("a"), new.id, 5).expect("delete");
        put(store, "a/b", "inside");
        assert_eq!(listed(store), ["a/b"]);
    });
}

#[test]
fn a_move_is_all_or_nothing() {
    on_both(|store| {
        let a = put(store, "d/a", "A");
        let b = put(store, "d/b", "B");
        let target = put(store, "over", "OLD");

        let stale = [
            moving("d/a", a, "e/a", None),
            moving("d/b", RevId(9), "e/b", None),
        ];
        assert!(matches!(
            store.move_all(&stale, 2),
            Err(Error::Conflict { .. })
        ));
        let taken = [moving("d/a", a, "over", None)];
        assert!(matches!(
            store.move_all(&taken, 2),
            Err(Error::Conflict { .. })
        ));
        let clash = [moving("d/a", a, "over/a", None)];
        assert!(matches!(
            store.move_all(&clash, 2),
            Err(Error::PathConflict { .. })
        ));
        let among = [moving("d/a", a, "x", None), moving("d/b", b, "x/y", None)];
        assert!(matches!(
            store.move_all(&among, 2),
            Err(Error::PathConflict { .. })
        ));
        let twice = [moving("d/a", a, "x", None), moving("d/b", b, "x", None)];
        assert!(matches!(store.move_all(&twice, 2), Err(Error::BadPath(_))));
        assert_eq!(listed(store), ["d/a", "d/b", "over"], "nothing moved");

        let both = [moving("d/a", a, "e/a", None), moving("d/b", b, "e/b", None)];
        store.move_all(&both, 3).expect("move");
        assert_eq!(listed(store), ["e/a", "e/b", "over"]);
        assert_eq!(body(store, "e/a").as_deref(), Some("A"));

        // Over another document: its old content stays in its history.
        let head = store.read(&path("e/a"), None).expect("head").rev.id;
        let onto = [moving("e/a", head, "over", Some(target))];
        let revs = store.move_all(&onto, 4).expect("replace");
        assert_eq!(revs[0].parent, Some(target));
        assert_eq!(body(store, "over").as_deref(), Some("A"));
        assert_eq!(store.read(&path("over"), Some(1)).expect("old").body, "OLD");
        assert_eq!(listed(store), ["e/b", "over"]);
    });
}

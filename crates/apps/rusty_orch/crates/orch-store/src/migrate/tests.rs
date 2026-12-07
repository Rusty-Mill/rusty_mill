//! The marker's durability (D~lel:1354:marker-sync-fault-seam): if the
//! directory sync after writing `migrating` fails, no table file is made.

use std::cell::Cell;
use std::io;

use super::*;
use crate::Store;
use rusty_multimodal_db_engine::test_support::fresh_temp_dir;

#[test]
fn a_failed_marker_sync_stops_before_any_table_file() {
    let root = fresh_temp_dir("orch_store_migrate_marker_sync").expect("temp dir");
    let (src, dst) = (root.join("map"), root.join("seg"));
    drop(Store::open(&src).expect("open"));
    let calls = Cell::new(0);
    let failing = |_: &Path| -> io::Result<()> {
        calls.set(calls.get() + 1);
        Err(io::Error::other("dropped directory sync"))
    };
    let result = run(&src, &dst, Layout::Segments, &failing);
    assert!(matches!(
        result,
        Err(StoreError::Engine(DurabilityError::Io(_)))
    ));
    assert_eq!(calls.get(), 1, "the marker's sync was the first");
    let mut names: Vec<String> = fs::read_dir(&dst)
        .expect("dst")
        .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names, [LOCK_FILE, MIGRATING_FILE], "no table file made");
}

#[test]
fn json_strings_are_escaped() {
    assert_eq!(json_string("a\"b\\c\n"), "\"a\\\"b\\\\c\\u000a\"");
}

#[test]
fn migrate_folds_the_legacy_table_and_rollback_reads_the_same() {
    use crate::assignments::legacy_record;
    use crate::record::{ById, Revision};
    use orch_core::GoalId;
    use rusty_multimodal_db_engine::generic::GenericMmapStore;

    let root = fresh_temp_dir("orch_store_migrate_fold").expect("temp dir");
    let (src, seg, back) = (root.join("map"), root.join("seg"), root.join("back"));
    let goal = GoalId::from_raw(1);
    fs::create_dir_all(&src).expect("src");
    drop(
        GenericMmapStore::<_, ById, Revision>::create(
            vec![legacy_record(goal, 3, 2)],
            &src.join(LEGACY_ASSIGNMENTS_FILE),
        )
        .expect("v1"),
    );
    let before = Store::open(&src)
        .expect("open")
        .load_factory(goal)
        .expect("v1");

    let report = to_segments(&src, &seg).expect("migrate");
    let folded = report.folded.expect("folded");
    assert_eq!(folded.copied, 1);
    assert!(!src.join(LEGACY_ASSIGNMENTS_FILE).exists());
    assert!(src.join(&folded.retired_as).exists());
    assert!(!seg.join(&folded.retired_as).exists(), "not copied");
    let json = fs::read_to_string(seg.join(MIGRATION_FILE)).expect("record");
    assert!(json.contains("\"folded\": {\"copied\": 1"), "{json}");
    let assignments = report
        .tables
        .iter()
        .find(|t| t.file == crate::ASSIGNMENTS_FILE);
    assert_eq!(assignments.and_then(|t| t.records), Some(1));

    to_map(&seg, &back).expect("rollback");
    let after = Store::open(&back)
        .expect("open")
        .load_factory(goal)
        .expect("v2");
    assert_eq!(after, before);
    assert_eq!(
        Store::open(&src)
            .expect("source")
            .load_factory(goal)
            .expect("v2"),
        before
    );
}

#[test]
fn a_refused_source_is_left_unfolded() {
    use crate::assignments::legacy_record;
    use crate::record::{ById, Revision};
    use orch_core::GoalId;
    use rusty_multimodal_db_engine::generic::GenericMmapStore;

    let root = fresh_temp_dir("orch_store_migrate_refuse_unfolded").expect("temp dir");
    let (src, dst) = (root.join("map"), root.join("seg"));
    fs::create_dir_all(&src).expect("src");
    let v1 = src.join(LEGACY_ASSIGNMENTS_FILE);
    drop(
        GenericMmapStore::<_, ById, Revision>::create(
            vec![legacy_record(GoalId::from_raw(1), 3, 2)],
            &v1,
        )
        .expect("v1"),
    );
    drop(Store::open(&src).expect("open"));
    fs::write(src.join("future.mmap"), b"?").expect("unknown");
    let v1_bytes = fs::read(&v1).expect("v1 bytes");
    let v2_bytes = fs::read(src.join(crate::ASSIGNMENTS_FILE)).expect("v2 bytes");
    let names = |d: &Path| {
        let mut v: Vec<String> = fs::read_dir(d)
            .expect("dir")
            .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
            .collect();
        v.sort();
        v
    };
    let before = names(&src);

    let refused = to_segments(&src, &dst);
    assert!(
        matches!(&refused, Err(StoreError::MigrationRefused(why)) if why.contains("future.mmap")),
        "{refused:?}"
    );
    assert_eq!(names(&src), before, "nothing renamed");
    assert_eq!(fs::read(&v1).expect("v1"), v1_bytes, "v1 unchanged");
    assert_eq!(
        fs::read(src.join(crate::ASSIGNMENTS_FILE)).expect("v2"),
        v2_bytes,
        "v2 unchanged"
    );

    // Stray v1 companions with no v1 main file are refused too. The v1
    // store's own companions stay behind as strays, plus one more; which
    // one `read_dir` names first is not fixed.
    fs::remove_file(src.join("future.mmap")).expect("rm");
    fs::remove_file(&v1).expect("drop the v1 main file");
    fs::write(src.join("assignments.mmap.blob"), b"stray").expect("stray");
    let refused = to_segments(&src, &root.join("seg2"));
    assert!(
        matches!(&refused, Err(StoreError::MigrationRefused(why))
            if why.contains("assignments.mmap.") && why.contains("not a table")),
        "{refused:?}"
    );
}

#[test]
fn a_v1_only_source_keeps_its_assignments_through_both_directions() {
    use crate::assignments::legacy_record;
    use crate::record::{ById, Revision};
    use orch_core::GoalId;
    use rusty_multimodal_db_engine::generic::GenericMmapStore;

    let root = fresh_temp_dir("orch_store_migrate_v1_only").expect("temp dir");
    let (src, seg, back) = (root.join("map"), root.join("seg"), root.join("back"));
    let goal = GoalId::from_raw(1);
    fs::create_dir_all(&src).expect("src");
    // No `Store::open` here: it would create an empty v2. Migrate needs only
    // the lock file, and v2 must not exist before the fold.
    fs::write(src.join(LOCK_FILE), b"").expect("lock file");
    drop(
        GenericMmapStore::<_, ById, Revision>::create(
            vec![legacy_record(goal, 3, 2)],
            &src.join(LEGACY_ASSIGNMENTS_FILE),
        )
        .expect("v1"),
    );
    assert!(!src.join(crate::ASSIGNMENTS_FILE).exists());

    let report = to_segments(&src, &seg).expect("migrate");
    assert_eq!(report.folded.as_ref().map(|f| f.copied), Some(1));
    let row = report
        .tables
        .iter()
        .find(|t| t.file == crate::ASSIGNMENTS_FILE);
    assert_eq!(
        row.and_then(|t| t.records),
        Some(1),
        "the folded table is copied"
    );
    assert!(seg.join(crate::ASSIGNMENTS_FILE).exists());

    to_map(&seg, &back).expect("rollback");
    let factory = Store::open(&back)
        .expect("open")
        .load_factory(goal)
        .expect("load");
    let root_assignment = factory.assignment("root").expect("root survives");
    assert_eq!(root_assignment.generation, 2);
}

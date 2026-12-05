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

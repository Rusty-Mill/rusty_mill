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

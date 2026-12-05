//! The legacy fold (#1354 slice 1): every goal's factory reads the same,
//! the v1 file is renamed and still opens, and a taken name changes nothing.

use std::path::{Path, PathBuf};

use orch_core::factory::{Grant, Identity};
use orch_core::GoalId;
use rusty_multimodal_db_engine::dir_lock::DirLock;
use rusty_multimodal_db_engine::test_support::fresh_temp_dir;

use super::*;
use crate::assignments::legacy_record;
use crate::{Store, LOCK_FILE};

fn goal(n: u64) -> GoalId {
    GoalId::from_raw(n)
}

/// Goal 1 only in v1, goal 2 in v1 and (newer) v2, goal 3 only in v2.
fn mixed(label: &str) -> PathBuf {
    let dir = fresh_temp_dir(&format!("orch_store_fold_{label}")).expect("temp dir");
    let v1 = vec![legacy_record(goal(1), 3, 2), legacy_record(goal(2), 1, 1)];
    drop(V1::create(v1, &dir.join(LEGACY_ASSIGNMENTS_FILE)).expect("v1"));
    let mut store = Store::open(&dir).expect("open");
    for g in [goal(2), goal(3)] {
        let mut f = store.load_factory(g).expect("load");
        let grant = Grant {
            projects: vec!["orch".into()],
            delegation_budget: 0,
            call_budget: 9,
            lease: None,
        };
        let identity = Identity {
            id: "orch".into(),
            target: "rusty_orch run".into(),
        };
        f.take_over("root", identity, grant).expect("take over");
        store.save_factory(g, &f).expect("save v2");
    }
    dir
}

fn read_all(dir: &Path) -> Vec<Factory> {
    let store = Store::open(dir).expect("open");
    (1..=3)
        .map(|n| store.load_factory(goal(n)).expect("load"))
        .collect()
}

fn names(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(dir)
        .expect("dir")
        .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}

#[test]
fn the_fold_keeps_every_factory_and_renames_the_v1_file() {
    let dir = mixed("keeps");
    let before = read_all(&dir);
    let folded = {
        let _lock = DirLock::acquire(&dir, LOCK_FILE).expect("lock");
        fold_legacy(&dir, "2026-12-05").expect("fold")
    };
    let folded = folded.expect("there was a v1 file");
    assert_eq!(folded.copied, 1, "only goal 1 lacked a v2 record");
    assert_eq!(folded.retired_as, "assignments.mmap.retired-2026-12-05");
    let after = names(&dir);
    assert!(!after.contains(&LEGACY_ASSIGNMENTS_FILE.to_owned()));
    assert!(after.contains(&folded.retired_as));
    for name in &after {
        if name.starts_with("assignments.mmap") {
            assert!(is_retired(name), "{name} left unretired");
        }
    }
    assert_eq!(read_all(&dir), before, "no factory changed");
    let retired = V1::open_portable(&dir.join(&folded.retired_as)).expect("still opens");
    assert_eq!(retired.all_ids().len(), 2, "nothing deleted");
}

#[test]
fn a_second_fold_finds_nothing() {
    let dir = mixed("twice");
    let _lock = DirLock::acquire(&dir, LOCK_FILE).expect("lock");
    assert!(fold_legacy(&dir, "2026-12-05").expect("fold").is_some());
    let before = names(&dir);
    assert_eq!(fold_legacy(&dir, "2026-12-06").expect("again"), None);
    assert_eq!(names(&dir), before);
}

#[test]
fn a_taken_retired_name_changes_nothing() {
    let dir = mixed("taken");
    fs::write(dir.join("assignments.mmap.retired-2026-12-05"), b"x").expect("write");
    let before = names(&dir);
    let v2_before = fs::read(dir.join(ASSIGNMENTS_FILE)).expect("v2");
    let _lock = DirLock::acquire(&dir, LOCK_FILE).expect("lock");
    assert!(matches!(
        fold_legacy(&dir, "2026-12-05"),
        Err(StoreError::MigrationRefused(_))
    ));
    assert_eq!(names(&dir), before);
    assert_eq!(fs::read(dir.join(ASSIGNMENTS_FILE)).expect("v2"), v2_before);
}

#[test]
fn dates_are_utc_calendar_days() {
    assert_eq!(utc_date(0), "1970-01-01");
    assert_eq!(utc_date(951_868_799), "2000-02-29");
    assert_eq!(utc_date(1_764_892_800), "2025-12-05");
}

//! PAGED-T7 (paged-records design §13): both migration tools under the
//! real lock protocol, including another process's `open_segments` of
//! `dst` returning `Locked` at every step of a run.

use super::*;
use crate::generic::query::{Delete, Replace, TryGetById, UpdateField};
use crate::generic::traits::Record;
use crate::test_support::fresh_temp_dir;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::process::Command;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Task {
    id: u32,
    list: u8,
    rank: i64,
    title: String,
}

impl Record for Task {
    type Id = u32;
    fn id(&self) -> u32 {
        self.id
    }
}

impl SchemaTag for Task {
    const SCHEMA_TAG: &'static str = "migrate::tests::Task";
}

struct List;
impl IndexedField<List> for Task {
    type IndexValue = u8;
    fn indexed_value(&self) -> &u8 {
        &self.list
    }
}

struct Rank;
impl ScannableField<Rank> for Task {
    type ScanValue = i64;
    fn scannable_value(&self) -> i64 {
        self.rank
    }
    fn set_scannable_value(&mut self, value: i64) {
        self.rank = value;
    }
}

type Map = GenericMmapStore<Task, List, Rank>;
type Segments = SegmentStore<Task, List, Rank>;
type Oracle = BTreeMap<u32, Task>;

/// The env var the child-process helper reads the store path from.
const CHILD_PATH: &str = "MMDB_PAGED_T7_LOCKED_PATH";
/// The helper's full test name, for `--exact`.
const CHILD_TEST: &str = "generic::migrate::tests::child_open_segments_is_locked";

fn small() -> HeapOptions {
    HeapOptions {
        segment_bytes: crate::generic::segment_log::MIN_SEGMENT_BYTES,
    }
}

fn task(id: u32, version: u32) -> Task {
    Task {
        id,
        list: (id % 3) as u8,
        rank: i64::from(id) * 10 + i64::from(version),
        title: format!("task {id} version {version}: {}", "y".repeat(200)),
    }
}

fn path_in(label: &str) -> PathBuf {
    fresh_temp_dir(label).unwrap().join("tasks.mmap")
}

/// A map-layout store at `path` touched in every way that leaves state
/// outside the blob: runtime inserts (insert log), replaces, deletes and
/// slot-only updates. Enough records to fill several 64 KiB segments.
/// Returns what it should hold.
fn map_store_with_history(path: &Path) -> Oracle {
    let mut oracle: Oracle = (0..300).map(|id| (id, task(id, 0))).collect();
    let mut store = Map::create(oracle.values().cloned().collect(), path).unwrap();
    for id in 300..400 {
        store.insert(task(id, 0)).unwrap();
        oracle.insert(id, task(id, 0));
    }
    for id in (0..400).step_by(7) {
        store.replace(task(id, 1)).unwrap();
        oracle.insert(id, task(id, 1));
    }
    for id in (0..400).step_by(11) {
        store.delete(id).unwrap();
        oracle.remove(&id);
    }
    for id in (1..400).step_by(5) {
        if UpdateField::<Task, Rank>::update(&mut store, id, -i64::from(id)).is_ok() {
            oracle.get_mut(&id).unwrap().rank = -i64::from(id);
        }
    }
    Flush::flush(&store).unwrap();
    drop(store);
    oracle
}

/// A file of the store the core does not own (a per-field slot file, say):
/// migration must copy it unchanged.
fn add_companion(path: &Path, suffix: &str, bytes: &[u8]) {
    std::fs::write(with_suffix(path, suffix), bytes).unwrap();
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".");
    name.push(suffix);
    PathBuf::from(name)
}

/// Every file in `path`'s directory, by name, with its bytes.
fn snapshot(path: &Path) -> BTreeMap<String, Vec<u8>> {
    std::fs::read_dir(path.parent().unwrap())
        .unwrap()
        .map(|entry| {
            let entry = entry.unwrap();
            (
                entry.file_name().to_string_lossy().into_owned(),
                std::fs::read(entry.path()).unwrap(),
            )
        })
        .collect()
}

fn assert_segments_hold(path: &Path, oracle: &Oracle) {
    let store = Segments::open_segments(path, small()).unwrap();
    assert_eq!(store.id_count(), oracle.len());
    for (id, want) in oracle {
        assert_eq!(store.try_get(*id).unwrap().as_ref(), Some(want), "id {id}");
    }
    store.close().unwrap();
}

fn assert_map_holds(path: &Path, oracle: &Oracle) {
    let store = Map::open_portable(path).unwrap();
    assert_eq!(store.id_count(), oracle.len());
    for (id, want) in oracle {
        assert_eq!(store.get(*id).as_ref(), Some(want), "id {id}");
    }
}

fn is_locked<T>(result: Result<T, DurabilityError>) -> bool {
    matches!(result, Err(DurabilityError::Locked { .. }))
}

fn is_already_exists<T>(result: Result<T, DurabilityError>) -> bool {
    matches!(result, Err(DurabilityError::Io(e)) if e.kind() == std::io::ErrorKind::AlreadyExists)
}

#[test]
fn to_segments_matches_src_record_for_record_and_leaves_src_unchanged() {
    let src = path_in("migrate_seg_src");
    let dst = path_in("migrate_seg_dst");
    let oracle = map_store_with_history(&src);
    add_companion(&src, "rank.slots", b"per-field slots, copied as bytes");
    add_companion(&src, "edges", b"an edge blob");
    add_companion(&src, "hint-000001.tmp", b"a stale temp file");
    std::fs::write(src.parent().unwrap().join("other.mmap"), b"another store").unwrap();
    let before = snapshot(&src);

    let report = migrate_to_segments::<Task, List, Rank>(&src, &dst, small()).unwrap();

    assert_eq!(snapshot(&src), before, "src bytes are unchanged");
    assert_eq!(report.records, oracle.len() as u64);
    assert_eq!(report.files_copied, 2, "{report:?}");
    for suffix in ["rank.slots", "edges"] {
        assert_eq!(
            std::fs::read(with_suffix(&dst, suffix)).unwrap(),
            before[&format!("tasks.mmap.{suffix}")],
            "{suffix} copied unchanged"
        );
    }
    let after = snapshot(&dst);
    assert!(after.keys().any(|name| name.contains(".seg-")), "{after:?}");
    for absent in [".records", ".inserts", ".tmp", "other"] {
        assert!(
            !after.keys().any(|name| name.contains(absent)),
            "{absent} not copied: {after:?}"
        );
    }
    assert_segments_hold(&dst, &oracle);
}

#[test]
fn to_map_matches_src_record_for_record_and_leaves_src_unchanged() {
    let src = path_in("migrate_map_src");
    let dst = path_in("migrate_map_dst");
    let mut oracle = Oracle::new();
    let mut store = Segments::create_segments(&src, small()).unwrap();
    for id in 0..400 {
        store.insert(task(id, 0)).unwrap();
        oracle.insert(id, task(id, 0));
    }
    for id in (0..400).step_by(9) {
        store.delete(id).unwrap();
        oracle.remove(&id);
    }
    for id in (1..400).step_by(4) {
        if UpdateField::<Task, Rank>::update(&mut store, id, 7).is_ok() {
            oracle.get_mut(&id).unwrap().rank = 7;
        }
    }
    store.close().unwrap();
    add_companion(&src, "rank.slots", b"per-field slots");
    let before = snapshot(&src);

    let report = migrate_to_map::<Task, List, Rank>(&src, &dst, small()).unwrap();

    assert_eq!(snapshot(&src), before, "src bytes are unchanged");
    assert_eq!(report.records, oracle.len() as u64);
    assert_eq!(report.files_copied, 1, "{report:?}");
    let after = snapshot(&dst);
    assert!(
        !after
            .keys()
            .any(|name| name.contains(".seg-") || name.contains(".hint-")),
        "{after:?}"
    );
    assert_map_holds(&dst, &oracle);
}

#[test]
fn each_layout_refuses_the_other_after_a_migration() {
    let src = path_in("migrate_layout_src");
    let dst = path_in("migrate_layout_dst");
    map_store_with_history(&src);
    migrate_to_segments::<Task, List, Rank>(&src, &dst, small()).unwrap();
    assert!(matches!(
        Segments::open_segments(&src, small()),
        Err(DurabilityError::NeedsMigration { .. })
    ));
    assert!(matches!(
        Map::open_portable(&dst),
        Err(DurabilityError::LayoutMismatch { .. })
    ));
    let again = path_in("migrate_layout_again");
    assert!(matches!(
        migrate_to_segments::<Task, List, Rank>(&dst, &again, small()),
        Err(DurabilityError::LayoutMismatch { .. })
    ));
    assert!(matches!(
        migrate_to_map::<Task, List, Rank>(&src, &again, small()),
        Err(DurabilityError::NeedsMigration { .. })
    ));
}

#[test]
fn an_existing_dst_is_refused_and_left_alone() {
    let src = path_in("migrate_exists_src");
    map_store_with_history(&src);
    for existing in ["", "seg-000001", "rank.slots", "records"] {
        let dst = path_in("migrate_exists_dst");
        let file = if existing.is_empty() {
            dst.clone()
        } else {
            with_suffix(&dst, existing)
        };
        std::fs::write(&file, b"someone else's").unwrap();
        assert!(
            is_already_exists(migrate_to_segments::<Task, List, Rank>(&src, &dst, small())),
            "{existing}"
        );
        assert_eq!(std::fs::read(&file).unwrap(), b"someone else's");
    }

    let seg_src = path_in("migrate_exists_seg_src");
    drop(Segments::create_segments(&seg_src, small()).unwrap());
    let dst = path_in("migrate_exists_map_dst");
    std::fs::write(with_suffix(&dst, "inserts"), b"x").unwrap();
    assert!(is_already_exists(migrate_to_map::<Task, List, Rank>(
        &seg_src,
        &dst,
        small()
    )));
}

#[test]
fn a_stale_empty_lock_from_an_earlier_run_is_reused() {
    let src = path_in("migrate_stale_lock_src");
    let dst = path_in("migrate_stale_lock_dst");
    let oracle = map_store_with_history(&src);
    std::fs::write(with_suffix(&dst, "lock"), b"").unwrap();
    migrate_to_segments::<Task, List, Rank>(&src, &dst, small()).unwrap();
    assert_segments_hold(&dst, &oracle);

    let back = path_in("migrate_stale_lock_back");
    std::fs::write(with_suffix(&back, "lock"), b"").unwrap();
    migrate_to_map::<Task, List, Rank>(&dst, &back, small()).unwrap();
    assert_map_holds(&back, &oracle);
}

#[test]
fn migration_refuses_while_dst_lock_is_held() {
    let src = path_in("migrate_held_src");
    let dst = path_in("migrate_held_dst");
    map_store_with_history(&src);
    let held = acquire_lock(&dst).unwrap();
    assert!(is_locked(migrate_to_segments::<Task, List, Rank>(
        &src,
        &dst,
        small()
    )));
    drop(held);
    migrate_to_segments::<Task, List, Rank>(&src, &dst, small()).unwrap();

    let back = path_in("migrate_held_back");
    let held = acquire_lock(&back).unwrap();
    assert!(is_locked(migrate_to_map::<Task, List, Rank>(
        &dst,
        &back,
        small()
    )));
    drop(held);
    // The segment source's own lock is taken too.
    let open = Segments::open_segments(&dst, small()).unwrap();
    assert!(is_locked(migrate_to_map::<Task, List, Rank>(
        &dst,
        &back,
        small()
    )));
    drop(open);
    migrate_to_map::<Task, List, Rank>(&dst, &back, small()).unwrap();
}

/// Run this test binary again, filtered to [`child_open_segments_is_locked`],
/// so another process tries `open_segments(path)`. True when that process
/// found the store `Locked`.
fn child_finds_locked(path: &Path) -> bool {
    let output = Command::new(std::env::current_exe().unwrap())
        .args([CHILD_TEST, "--exact", "--ignored", "--test-threads=1"])
        .env(CHILD_PATH, path)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    // A filter that matched nothing would also exit 0.
    assert!(
        stdout.contains("1 passed") || stdout.contains("1 failed"),
        "the child ran no test: {stdout}"
    );
    output.status.success()
}

/// Not a test on its own: [`child_finds_locked`] runs it in a child
/// process. Passes only when `open_segments` returns `Locked`.
#[test]
#[ignore = "run by child_finds_locked in a child process"]
fn child_open_segments_is_locked() {
    let Some(path) = std::env::var_os(CHILD_PATH) else {
        return;
    };
    let result = Segments::open_segments(Path::new(&path), small());
    assert!(is_locked(result), "open_segments was not Locked");
}

/// At every step of a run, `open_segments(dst)` from this process and from
/// another returns `Locked`, and verify itself never does (it reopens under
/// the lock it already holds).
fn assert_locked_at_every_step(
    dst: &Path,
    also_locked: Option<&Path>,
    run: impl FnOnce(&mut dyn FnMut(Step)) -> Result<MigrationReport, DurabilityError>,
) {
    let mut seen = Vec::new();
    let mut observe = |step: Step| {
        assert!(
            is_locked(Segments::open_segments(dst, small())),
            "{step:?}: same process"
        );
        assert!(child_finds_locked(dst), "{step:?}: another process");
        if let Some(src) = also_locked {
            assert!(
                is_locked(Segments::open_segments(src, small())),
                "{step:?}: src"
            );
        }
        seen.push(step);
    };
    run(&mut observe).unwrap();
    assert_eq!(
        seen,
        [
            Step::Locked,
            Step::Written,
            Step::Copied,
            Step::Synced,
            Step::Reopened
        ]
    );
}

#[test]
fn dst_is_locked_against_other_processes_throughout_each_direction() {
    let src = path_in("migrate_child_src");
    let dst = path_in("migrate_child_dst");
    let oracle = map_store_with_history(&src);
    assert_locked_at_every_step(&dst, None, |observe| {
        migrate_to_segments_observed::<Task, List, Rank>(&src, &dst, small(), observe)
    });
    // Released on return.
    assert_segments_hold(&dst, &oracle);
    assert!(!child_finds_locked(&dst), "free after the run");

    let back = path_in("migrate_child_back");
    assert_locked_at_every_step(&back, Some(&dst), |observe| {
        migrate_to_map_observed::<Task, List, Rank>(&dst, &back, small(), observe)
    });
    assert_map_holds(&back, &oracle);
}

#[test]
fn migrate_write_and_migrate_back_keeps_every_post_cutover_write() {
    let src = path_in("migrate_round_src");
    let seg = path_in("migrate_round_seg");
    let back = path_in("migrate_round_back");
    let mut oracle = map_store_with_history(&src);
    add_companion(&src, "rank.slots", b"carried through both directions");
    migrate_to_segments::<Task, List, Rank>(&src, &seg, small()).unwrap();

    // The consumer cuts over and accepts writes on the segment store.
    let mut store = Segments::open_segments(&seg, small()).unwrap();
    for id in 1_000..1_100 {
        store.insert(task(id, 0)).unwrap();
        oracle.insert(id, task(id, 0));
    }
    for id in oracle.keys().copied().step_by(3).collect::<Vec<_>>() {
        store.replace(task(id, 9)).unwrap();
        oracle.insert(id, task(id, 9));
    }
    for id in oracle.keys().copied().step_by(13).collect::<Vec<_>>() {
        store.delete(id).unwrap();
        oracle.remove(&id);
    }
    for id in oracle.keys().copied().step_by(6).collect::<Vec<_>>() {
        UpdateField::<Task, Rank>::update(&mut store, id, 4_242).unwrap();
        oracle.get_mut(&id).unwrap().rank = 4_242;
    }
    store.close().unwrap();

    // Rollback after the cutover: the reverse tool, on a stopped consumer.
    let report = migrate_to_map::<Task, List, Rank>(&seg, &back, small()).unwrap();
    assert_eq!(report.records, oracle.len() as u64);
    assert_map_holds(&back, &oracle);
    assert_eq!(
        std::fs::read(with_suffix(&back, "rank.slots")).unwrap(),
        b"carried through both directions"
    );
}

#[test]
fn companion_selection_rebuilds_the_core_and_copies_the_rest() {
    use super::is_companion;
    use super::Direction::{ToMap, ToSegments};
    for suffix in [
        "rank.slots",
        "edges",
        "edges.inserts",
        "follows.edges",
        "relations",
    ] {
        assert!(is_companion(suffix, ToSegments), "{suffix}");
        assert!(is_companion(suffix, ToMap), "{suffix}");
    }
    for suffix in ["records", "inserts", "lock", "edges.tmp"] {
        assert!(!is_companion(suffix, ToSegments), "{suffix}");
        assert!(!is_companion(suffix, ToMap), "{suffix}");
    }
    for suffix in ["seg-000001", "hint-000012", "seg-1234567"] {
        assert!(!is_companion(suffix, ToMap), "{suffix}");
    }
    assert!(
        is_companion("seg-notes.edges", ToMap),
        "a label, not a segment"
    );
}

/// A clean segment fixture with a real active hint and overlaid slot values.
fn clean_segment_source(path: &Path) -> Oracle {
    let mut oracle: Oracle = (0..8).map(|id| (id, task(id, 0))).collect();
    let mut store = Segments::create_segments(path, small()).unwrap();
    for record in oracle.values() {
        store.insert(record.clone()).unwrap();
    }
    store.replace(task(2, 1)).unwrap();
    oracle.insert(2, task(2, 1));
    store.delete(3).unwrap();
    oracle.remove(&3);
    UpdateField::<Task, Rank>::update(&mut store, 4, -99).unwrap();
    oracle.get_mut(&4).unwrap().rank = -99;
    store.close().unwrap();
    assert!(snapshot(path).keys().any(|name| name.contains(".hint-")));
    oracle
}

#[test]
fn refused_reverse_migration_preserves_source_bytes_hint_and_readability() {
    let src = path_in("migrate_refused_source");
    let oracle = clean_segment_source(&src);
    add_companion(&src, "rank.slots", b"source companion");
    let before = snapshot(&src);
    let dst = path_in("migrate_refused_target");
    std::fs::write(&dst, b"occupied").unwrap();
    assert!(is_already_exists(migrate_to_map::<Task, List, Rank>(
        &src,
        &dst,
        small()
    )));
    assert_eq!(snapshot(&src), before);
    assert_eq!(std::fs::read(&dst).unwrap(), b"occupied");
    assert_segments_hold(&src, &oracle);
    assert_eq!(snapshot(&src), before);

    let dst = path_in("migrate_refused_locked_target");
    let held = acquire_lock(&dst).unwrap();
    assert!(is_locked(migrate_to_map::<Task, List, Rank>(
        &src,
        &dst,
        small()
    )));
    assert_eq!(snapshot(&src), before);
    drop(held);
    assert_segments_hold(&src, &oracle);
    assert_eq!(snapshot(&src), before);
}

#[cfg(feature = "test-support")]
#[test]
fn failed_reverse_verification_preserves_source_bytes_hint_and_readability() {
    use crate::test_support::{arm_fault, take_fault, Fault};
    let src = path_in("migrate_verify_source");
    let dst = path_in("migrate_verify_target");
    let oracle = clean_segment_source(&src);
    add_companion(&src, "rank.slots", b"source companion");
    let before = snapshot(&src);
    arm_fault(Fault::MigrationVerify);
    let result = migrate_to_map::<Task, List, Rank>(&src, &dst, small());
    assert!(
        matches!(result, Err(DurabilityError::Io(ref e))
        if e.kind() == std::io::ErrorKind::InvalidData
            && e.to_string().contains("injected verification failure")),
        "{result:?}"
    );
    assert!(take_fault(|fault| fault == Fault::MigrationVerify).is_none());
    assert_eq!(snapshot(&src), before);
    assert_segments_hold(&src, &oracle);
    assert_eq!(snapshot(&src), before);
    // The failure happened after writing/reopening the disposable destination.
    assert_map_holds(&dst, &oracle);
}

#[test]
fn overlapping_prefixes_are_refused_before_writes_in_both_directions() {
    for to_map in [false, true] {
        for (src_name, dst_name) in [
            ("tasks", "tasks.new"),
            ("tasks.new", "tasks"),
            ("tasks", "tasks"),
            ("tasks", "tasks_backup"),
        ] {
            let dir = fresh_temp_dir("migrate_overlap").unwrap();
            let src = dir.join(src_name);
            // An alternate spelling of the same directory must also be caught.
            let dst = dir.join(".").join(dst_name);
            let oracle = if to_map {
                clean_segment_source(&src)
            } else {
                map_store_with_history(&src)
            };
            add_companion(&src, "rank.slots", b"copy only from this source");
            let before = snapshot(&src);
            let result = if to_map {
                migrate_to_map::<Task, List, Rank>(&src, &dst, small())
            } else {
                migrate_to_segments::<Task, List, Rank>(&src, &dst, small())
            };
            assert!(
                matches!(result, Err(DurabilityError::InvalidOptions(ref message))
                if message.contains("overlapping store prefixes")),
                "{result:?}"
            );
            assert_eq!(snapshot(&src), before, "refusal must write no files");
            if to_map {
                assert_segments_hold(&src, &oracle);
            } else {
                let records = Map::read_overlaid_records(&src).unwrap();
                let actual: Oracle = records
                    .into_iter()
                    .map(|record| (record.id, record))
                    .collect();
                assert_eq!(actual, oracle);
            }
            assert!(
                snapshot(&src) == before,
                "readability check changed source bytes"
            );
        }
    }
}

#[test]
fn nonoverlapping_companions_copy_in_both_directions_in_the_same_directory() {
    for to_map in [false, true] {
        let src = path_in("migrate_companion_neighbors");
        let dst = src.parent().unwrap().join("target");
        let oracle = if to_map {
            clean_segment_source(&src)
        } else {
            map_store_with_history(&src)
        };
        add_companion(&src, "rank.slots", b"slots");
        add_companion(&src, "edges.inserts", b"edge log");
        add_companion(&src, "edges.tmp", b"do not copy");
        std::fs::write(src.parent().unwrap().join("unrelated.edges"), b"other").unwrap();
        let before = snapshot(&src);
        let result = if to_map {
            migrate_to_map::<Task, List, Rank>(&src, &dst, small())
        } else {
            migrate_to_segments::<Task, List, Rank>(&src, &dst, small())
        }
        .unwrap();
        assert_eq!(result.files_copied, 2);
        assert_eq!(result.bytes_copied, 13);
        assert_eq!(
            std::fs::read(with_suffix(&dst, "rank.slots")).unwrap(),
            b"slots"
        );
        assert_eq!(
            std::fs::read(with_suffix(&dst, "edges.inserts")).unwrap(),
            b"edge log"
        );
        assert!(!with_suffix(&dst, "edges.tmp").exists());
        for (name, bytes) in before {
            assert_eq!(
                std::fs::read(src.parent().unwrap().join(name)).unwrap(),
                bytes
            );
        }
        if to_map {
            assert_map_holds(&dst, &oracle);
        } else {
            assert_segments_hold(&dst, &oracle);
        }
    }
}

#[test]
fn migrations_create_missing_destination_parents_in_both_directions() {
    for to_map in [false, true] {
        let src = path_in("migrate_missing_parent_source");
        let oracle = if to_map {
            clean_segment_source(&src)
        } else {
            map_store_with_history(&src)
        };
        add_companion(&src, "edges", b"source companion");
        let before = snapshot(&src);
        let root = fresh_temp_dir("migrate_missing_parent_target").unwrap();
        let dst = root.join("new").join("nested").join("tasks");
        assert!(!dst.parent().unwrap().exists());
        let report = if to_map {
            migrate_to_map::<Task, List, Rank>(&src, &dst, small())
        } else {
            migrate_to_segments::<Task, List, Rank>(&src, &dst, small())
        }
        .unwrap();
        assert_eq!(report.records, oracle.len() as u64);
        assert_eq!(report.files_copied, 1);
        assert_eq!(
            std::fs::read(with_suffix(&dst, "edges")).unwrap(),
            b"source companion"
        );
        assert!(snapshot(&src) == before, "source bytes and hint changed");
        if to_map {
            assert_map_holds(&dst, &oracle);
            assert_segments_hold(&src, &oracle);
            assert!(
                snapshot(&src) == before,
                "source changed after clean reopen"
            );
        } else {
            assert_segments_hold(&dst, &oracle);
        }
    }
}

#[test]
fn missing_parent_dotdot_alias_is_refused_without_creating_directories() {
    for to_map in [false, true] {
        let src = path_in("migrate_missing_parent_alias");
        if to_map {
            clean_segment_source(&src);
        } else {
            map_store_with_history(&src);
        }
        let before = snapshot(&src);
        let missing = src.parent().unwrap().join("not-created");
        let dst = missing.join("..").join("tasks.mmap.new");
        let result = if to_map {
            migrate_to_map::<Task, List, Rank>(&src, &dst, small())
        } else {
            migrate_to_segments::<Task, List, Rank>(&src, &dst, small())
        };
        assert!(
            matches!(result, Err(DurabilityError::InvalidOptions(_))),
            "{result:?}"
        );
        assert!(!missing.exists());
        assert!(snapshot(&src) == before, "alias refusal changed source");
    }
}

#[cfg(windows)]
#[test]
fn windows_case_aliases_are_refused_before_opening_either_store() {
    for to_map in [false, true] {
        for (source_name, target_name) in [
            ("tasks", "TASKS"),
            ("tasks", "TASKS.new"),
            ("tasks.new", "TASKS"),
            ("tâsks", "TÂSKS.new"),
        ] {
            let dir = fresh_temp_dir("migrate_windows_case_alias").unwrap();
            let src = dir.join(source_name);
            let dst = dir.join(target_name);
            let oracle = if to_map {
                clean_segment_source(&src)
            } else {
                map_store_with_history(&src)
            };
            add_companion(&src, "edges", b"unchanged source companion");
            let before = snapshot(&src);
            let result = if to_map {
                migrate_to_map::<Task, List, Rank>(&src, &dst, small())
            } else {
                migrate_to_segments::<Task, List, Rank>(&src, &dst, small())
            };
            assert!(
                matches!(result, Err(DurabilityError::InvalidOptions(_))),
                "{result:?}"
            );
            assert!(
                snapshot(&src) == before,
                "case alias refusal changed source"
            );
            if to_map {
                assert_segments_hold(&src, &oracle);
                assert!(snapshot(&src) == before, "source hint changed on reopen");
            } else {
                let actual: Oracle = Map::read_overlaid_records(&src)
                    .unwrap()
                    .into_iter()
                    .map(|record| (record.id, record))
                    .collect();
                assert_eq!(actual, oracle);
            }
        }
    }
}

#[cfg(windows)]
#[test]
fn windows_target_guard_refuses_case_aliases_but_reuses_stale_locks() {
    for to_map in [false, true] {
        let src = path_in("migrate_windows_target_source");
        let oracle = if to_map {
            clean_segment_source(&src)
        } else {
            map_store_with_history(&src)
        };
        add_companion(&src, "edges", b"copied companion");
        let before = snapshot(&src);
        let dir = fresh_temp_dir("migrate_windows_nonempty_target").unwrap();
        let dst = dir.join("target");
        let occupied = dir.join("TARGET.records");
        std::fs::write(&occupied, b"someone else's bytes").unwrap();
        let result = if to_map {
            migrate_to_map::<Task, List, Rank>(&src, &dst, small())
        } else {
            migrate_to_segments::<Task, List, Rank>(&src, &dst, small())
        };
        assert!(is_already_exists(result));
        assert_eq!(std::fs::read(&occupied).unwrap(), b"someone else's bytes");
        assert!(
            snapshot(&src) == before,
            "destination refusal changed source"
        );

        let dir = fresh_temp_dir("migrate_windows_stale_lock_target").unwrap();
        let dst = dir.join("target");
        std::fs::write(dir.join("TARGET.LOCK"), b"").unwrap();
        let report = if to_map {
            migrate_to_map::<Task, List, Rank>(&src, &dst, small())
        } else {
            migrate_to_segments::<Task, List, Rank>(&src, &dst, small())
        }
        .unwrap();
        assert_eq!(report.files_copied, 1);
        assert_eq!(
            std::fs::read(with_suffix(&dst, "edges")).unwrap(),
            b"copied companion"
        );
        assert!(
            snapshot(&src) == before,
            "successful migration changed source"
        );
        if to_map {
            assert_map_holds(&dst, &oracle);
        } else {
            assert_segments_hold(&dst, &oracle);
        }
    }
}

#[cfg(unix)]
#[test]
fn symlinked_destination_directory_cannot_hide_an_overlapping_prefix() {
    for to_map in [false, true] {
        let src = path_in("migrate_symlink_alias_source");
        if to_map {
            clean_segment_source(&src);
        } else {
            map_store_with_history(&src);
        }
        let before = snapshot(&src);
        let root = fresh_temp_dir("migrate_symlink_alias_target").unwrap();
        let alias = root.join("alias");
        std::os::unix::fs::symlink(src.parent().unwrap(), &alias).unwrap();
        let dst = alias.join("tasks.mmap.new");
        let result = if to_map {
            migrate_to_map::<Task, List, Rank>(&src, &dst, small())
        } else {
            migrate_to_segments::<Task, List, Rank>(&src, &dst, small())
        };
        assert!(
            matches!(result, Err(DurabilityError::InvalidOptions(_))),
            "{result:?}"
        );
        assert!(
            snapshot(&src) == before,
            "symlink alias refusal changed source"
        );
    }
}

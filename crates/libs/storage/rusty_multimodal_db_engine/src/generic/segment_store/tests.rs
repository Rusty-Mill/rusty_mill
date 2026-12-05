//! `SegmentStore`'s tests: the opt-in constructors, exclusion and layout
//! checks (PAGED-T8), checked reads through a production stack (PAGED-T2's
//! read cases), compaction, and PAGED-T1 against a brute-force oracle.

use super::*;
use crate::generic::production::GenericProductionStore;
use crate::generic::query::PageBy;
use crate::generic::slot_file::HEADER_LEN;
use crate::generic::store::Ordered;
use crate::generic::traits::{OrderedField, Record};
use crate::test_support::fresh_temp_dir;
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Task {
    id: u32,
    list: u8,
    rank: i64,
    due: i64,
    title: String,
}

impl Record for Task {
    type Id = u32;
    fn id(&self) -> u32 {
        self.id
    }
}

impl SchemaTag for Task {
    const SCHEMA_TAG: &'static str = "segment_store::tests::Task";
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

struct Due;
impl OrderedField<Due> for Task {
    type Key = i64;
    fn order_key(&self) -> i64 {
        self.due
    }
}

// Ordering by the scanned field itself, so an `Ordered<_, Task, Rank>`
// update re-keys the record.
impl OrderedField<Rank> for Task {
    type Key = i64;
    fn order_key(&self) -> i64 {
        self.rank
    }
}

type Store = SegmentStore<Task, List, Rank>;

fn small() -> HeapOptions {
    HeapOptions {
        segment_bytes: MIN_SEGMENT_BYTES,
    }
}

fn task(id: u32, version: u32) -> Task {
    Task {
        id,
        list: (id % 4) as u8,
        rank: i64::from(id) * 10 + i64::from(version),
        due: i64::from((id * 7_919 + version) % 1_000),
        title: format!("task {id} version {version}: {}", "x".repeat(120)),
    }
}

fn path_in(label: &str) -> std::path::PathBuf {
    fresh_temp_dir(label).unwrap().join("tasks.mmap")
}

#[test]
fn records_written_read_back_and_survive_reopen() {
    let path = path_in("segstore_round_trip");
    let mut store = Store::create_segments(&path, small()).unwrap();
    for id in 0..50 {
        store.insert(task(id, 0)).unwrap();
    }
    store.replace(task(7, 1)).unwrap();
    store.delete(9).unwrap();
    UpdateField::<Task, Rank>::update(&mut store, 3, -3).unwrap();
    assert_eq!(store.try_get(7).unwrap(), Some(task(7, 1)));
    assert_eq!(store.try_get(9).unwrap(), None);
    assert_eq!(store.try_get(3).unwrap().map(|t| t.rank), Some(-3));
    assert!(matches!(
        store.insert(task(7, 2)),
        Err(InsertError::Duplicate(7))
    ));
    store.close().unwrap();

    let store = Store::open_segments(&path, small()).unwrap();
    assert_eq!(store.id_count(), 49);
    assert_eq!(store.try_get(7).unwrap(), Some(task(7, 1)));
    assert_eq!(store.try_get(9).unwrap(), None);
    assert_eq!(
        store.try_get(3).unwrap().map(|t| t.rank),
        Some(-3),
        "slot overlay"
    );
    let mut in_list: Vec<u32> = store.filter_eq(&1);
    in_list.sort_unstable();
    let want: Vec<u32> = (0..50).filter(|id| id % 4 == 1 && *id != 9).collect();
    assert_eq!(in_list, want);
}

#[test]
fn a_second_open_of_the_same_path_is_locked_until_the_first_drops() {
    let path = path_in("segstore_lock");
    let first = Store::create_segments(&path, small()).unwrap();
    assert!(matches!(
        Store::open_segments(&path, small()),
        Err(DurabilityError::Locked { .. })
    ));
    drop(first);
    let second = Store::open_segments(&path, small()).unwrap();
    assert!(matches!(
        Store::create_segments(&path, small()),
        Err(DurabilityError::Locked { .. })
    ));
    drop(second);
    assert!(
        Store::create_segments(&path, small()).is_err(),
        "create refuses an existing store"
    );
}

#[test]
fn out_of_range_segment_bytes_are_refused() {
    let path = path_in("segstore_options");
    for segment_bytes in [MIN_SEGMENT_BYTES - 1, MAX_SEGMENT_BYTES + 1] {
        assert!(matches!(
            Store::create_segments(&path, HeapOptions { segment_bytes }),
            Err(DurabilityError::InvalidOptions(_))
        ));
    }
}

#[test]
fn each_layout_refuses_the_other() {
    let map_path = path_in("segstore_layout_map");
    drop(GenericMmapStore::<Task, List, Rank>::create(vec![task(1, 0)], &map_path).unwrap());
    assert!(matches!(
        Store::open_segments(&map_path, small()),
        Err(DurabilityError::NeedsMigration { .. })
    ));

    let seg_path = path_in("segstore_layout_seg");
    let mut store = Store::create_segments(&seg_path, small()).unwrap();
    store.insert(task(1, 0)).unwrap();
    drop(store);
    assert!(matches!(
        GenericMmapStore::<Task, List, Rank>::open_portable(&seg_path),
        Err(DurabilityError::LayoutMismatch { .. })
    ));
    assert!(matches!(
        GenericMmapStore::<Task, List, Rank>::open(Vec::new(), &seg_path),
        Err(DurabilityError::LayoutMismatch { .. })
    ));
}

#[test]
fn a_segment_from_another_store_is_foreign() {
    let a = path_in("segstore_foreign_a");
    let b = path_in("segstore_foreign_b");
    let mut store_a = Store::create_segments(&a, small()).unwrap();
    store_a.insert(task(1, 0)).unwrap();
    drop(store_a);
    let mut store_b = Store::create_segments(&b, small()).unwrap();
    store_b.insert(task(2, 0)).unwrap();
    store_b.seal_active_segment().unwrap();
    store_b.insert(task(3, 0)).unwrap();
    drop(store_b);
    // Segment 2 of store B dropped into store A, beside A's segment 1.
    let mut seg = b.as_os_str().to_owned();
    seg.push(".seg-000002");
    let mut into = a.as_os_str().to_owned();
    into.push(".seg-000002");
    std::fs::copy(&seg, &into).unwrap();
    assert!(matches!(
        Store::open_segments(&a, small()),
        Err(DurabilityError::ForeignSegment { .. })
    ));
}

/// The segment files on disk for the store at `path`, by name.
fn segment_files(path: &Path) -> Vec<String> {
    let prefix = format!("{}.seg-", path.file_name().unwrap().to_string_lossy());
    let mut names: Vec<String> = std::fs::read_dir(path.parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with(&prefix))
        .collect();
    names.sort();
    names
}

#[test]
fn an_open_after_create_stopped_before_the_slot_file_recovers() {
    let path = path_in("segstore_interrupted_create_open");
    // As if create published segment 1 and stopped before the slot file.
    drop(Store::create_segments(&path, small()).unwrap());
    std::fs::remove_file(&path).unwrap();

    let mut store = Store::open_segments(&path, small()).unwrap();
    assert_eq!(store.id_count(), 0);
    store.insert(task(1, 0)).unwrap();
    store.close().unwrap();
    let store = Store::open_segments(&path, small()).unwrap();
    assert_eq!(store.try_get(1).unwrap(), Some(task(1, 0)));
}

#[test]
fn a_retried_create_finishes_one_that_stopped_before_the_slot_file() {
    let path = path_in("segstore_interrupted_create_retry");
    drop(Store::create_segments(&path, small()).unwrap());
    std::fs::remove_file(&path).unwrap();

    let mut store = Store::create_segments(&path, small()).unwrap();
    assert_eq!(store.id_count(), 0);
    store.insert(task(1, 0)).unwrap();
    drop(store);
    let store = Store::open_segments(&path, small()).unwrap();
    assert_eq!(store.try_get(1).unwrap(), Some(task(1, 0)));
}

#[test]
fn an_interrupted_slot_header_on_an_empty_heap_is_rebuilt() {
    // As if create stopped inside the slot file's own create: the file
    // exists, sized or not, but its header never landed.
    for (label, bytes) in [
        ("segstore_torn_header_empty", Vec::new()),
        ("segstore_torn_header_zeroed", vec![0u8; HEADER_LEN]),
    ] {
        let path = path_in(label);
        drop(Store::create_segments(&path, small()).unwrap());
        std::fs::write(&path, &bytes).unwrap();
        let mut store = Store::open_segments(&path, small()).unwrap();
        assert_eq!(store.id_count(), 0, "{label}");
        store.insert(task(1, 0)).unwrap();
        store.close().unwrap();

        // A retried create finishes it the same way.
        let path = path_in(&format!("{label}_retry"));
        drop(Store::create_segments(&path, small()).unwrap());
        std::fs::write(&path, &bytes).unwrap();
        let mut store = Store::create_segments(&path, small()).unwrap();
        store.insert(task(1, 0)).unwrap();
        drop(store);
        let store = Store::open_segments(&path, small()).unwrap();
        assert_eq!(store.try_get(1).unwrap(), Some(task(1, 0)), "{label}");
    }
}

#[test]
fn a_torn_slot_header_beside_records_is_refused_never_reset() {
    let path = path_in("segstore_torn_header_records");
    let mut store = Store::create_segments(&path, small()).unwrap();
    store.insert(task(1, 0)).unwrap();
    store.close().unwrap();
    std::fs::write(&path, vec![0u8; HEADER_LEN]).unwrap();

    assert!(matches!(
        Store::open_segments(&path, small()),
        Err(DurabilityError::InvalidMagic)
    ));
    assert_eq!(
        std::fs::read(&path).unwrap(),
        vec![0u8; HEADER_LEN],
        "the slot file is untouched"
    );
}

#[test]
fn a_missing_slot_file_beside_records_is_refused_never_reset() {
    let path = path_in("segstore_missing_slots");
    let mut store = Store::create_segments(&path, small()).unwrap();
    for id in 0..10 {
        store.insert(task(id, 0)).unwrap();
    }
    store.close().unwrap();
    std::fs::remove_file(&path).unwrap();
    let before: Vec<Vec<u8>> = segment_files(&path)
        .iter()
        .map(|name| std::fs::read(path.with_file_name(name)).unwrap())
        .collect();

    let refused = |result: Result<Store, DurabilityError>| match result {
        Err(DurabilityError::Io(error)) => {
            assert_eq!(error.kind(), std::io::ErrorKind::NotFound, "{error}");
            assert!(error.to_string().contains("slot file"), "{error}");
        }
        Err(other) => panic!("unexpected error: {other}"),
        Ok(_) => panic!("a store with records and no slot file must not open"),
    };
    refused(Store::open_segments(&path, small()));
    refused(Store::create_segments(&path, small()));

    assert!(!path.exists(), "no slot file was made up");
    let after: Vec<Vec<u8>> = segment_files(&path)
        .iter()
        .map(|name| std::fs::read(path.with_file_name(name)).unwrap())
        .collect();
    assert_eq!(before, after, "the segments are untouched");
}

/// Flip the last payload byte of `id`'s live entry on disk.
fn corrupt_body_of(path: &Path, store: &Store, id: u32) {
    let (segment, end) = store.inner.body_end(&id).expect("a live body");
    let mut file = path.as_os_str().to_owned();
    file.push(format!(".seg-{segment:06}"));
    let mut bytes = std::fs::read(&file).unwrap();
    bytes[end as usize - 1] ^= 0xFF;
    std::fs::write(&file, &bytes).unwrap();
}

#[test]
fn a_corrupt_body_is_an_error_through_the_production_stack_and_poisons_writes() {
    let path = path_in("segstore_read_crc");
    let mut store = Store::create_segments(&path, small()).unwrap();
    for id in 0..10 {
        store.insert(task(id, 0)).unwrap();
    }
    let (segment, end) = store.inner.body_end(&4).expect("a live body");
    // Build the stack while every body is good, then corrupt one.
    let stack = GenericProductionStore::new(Ordered::<_, Task, Due>::try_new(store).unwrap());
    let mut file = path.as_os_str().to_owned();
    file.push(format!(".seg-{segment:06}"));
    let mut bytes = std::fs::read(&file).unwrap();
    bytes[end as usize - 1] ^= 0xFF;
    std::fs::write(&file, &bytes).unwrap();

    assert!(matches!(
        stack.try_get::<Task>(4),
        Err(DurabilityError::Corrupt { .. })
    ));
    assert_eq!(
        stack.try_get::<Task>(5).unwrap(),
        Some(task(5, 0)),
        "reads keep working"
    );
    assert!(matches!(
        stack.insert(task(99, 0)),
        Err(InsertError::Durability(DurabilityError::Poisoned { .. }))
    ));
}
#[test]
fn building_a_layer_over_a_corrupt_body_fails_instead_of_skipping_it() {
    let path = path_in("segstore_build_crc");
    let mut store = Store::create_segments(&path, small()).unwrap();
    for id in 0..10 {
        store.insert(task(id, 0)).unwrap();
    }
    corrupt_body_of(&path, &store, 6);
    assert!(matches!(
        Ordered::<_, Task, Due>::try_new(store),
        Err(DurabilityError::Corrupt { .. })
    ));
}

#[test]
fn compaction_reclaims_dead_segments_and_changes_no_read() {
    let path = path_in("segstore_compact");
    let mut store = Store::create_segments(&path, small()).unwrap();
    for id in 0..600 {
        store.insert(task(id, 0)).unwrap();
    }
    for id in 0..600 {
        store.replace(task(id, 1)).unwrap();
    }
    for id in (0..600).step_by(3) {
        store.delete(id).unwrap();
    }
    assert!(store.needs_compaction());
    let before = store.stats();
    let report = store.compact().unwrap();
    assert!(report.segments_compacted > 0, "{report:?}");
    assert!(report.bytes_reclaimed > 0);
    let after = store.stats();
    assert!(
        after.dead_bytes < before.dead_bytes,
        "{before:?} -> {after:?}"
    );
    for id in 0..600 {
        let want = (id % 3 != 0).then(|| task(id, 1));
        assert_eq!(store.try_get(id).unwrap(), want, "id {id}");
    }
    drop(store);
    let store = Store::open_segments(&path, small()).unwrap();
    for id in 0..600 {
        let want = (id % 3 != 0).then(|| task(id, 1));
        assert_eq!(store.try_get(id).unwrap(), want, "id {id} after reopen");
    }
}

#[test]
fn the_tombstone_budget_compacts_the_oldest_segment() {
    let path = path_in("segstore_budget");
    let mut store = Store::create_segments(&path, small()).unwrap();
    // A cold first segment that stays live and never gets half dead.
    for id in 0..300 {
        store.insert(task(id, 0)).unwrap();
    }
    store.seal_active_segment().unwrap();
    // Records inserted later and then deleted: compaction drops their
    // dead puts, but must carry each tombstone forward while the cold
    // segment survives, so tombstones pile up.
    for id in 1_000..4_000 {
        store.insert(task(id, 0)).unwrap();
    }
    for id in 1_000..4_000 {
        store.delete(id).unwrap();
    }
    store.compact().unwrap();
    let piled = store.stats();
    assert!(
        piled.tombstone_bytes * 100 > piled.bytes * 10,
        "tombstones over the 10% budget: {piled:?}"
    );
    // Over budget, the cold segment becomes a candidate; once it is gone
    // the tombstones' segment is the oldest and they can be dropped.
    for _ in 0..3 {
        store.compact().unwrap();
    }
    let after = store.stats();
    assert!(
        after.tombstone_bytes * 10 < piled.tombstone_bytes,
        "{piled:?} -> {after:?}"
    );
    for id in 0..300 {
        assert_eq!(store.try_get(id).unwrap(), Some(task(id, 0)));
    }
    drop(store);
    let store = Store::open_segments(&path, small()).unwrap();
    assert_eq!(store.id_count(), 300);
    assert_eq!(
        store.try_get(1_500).unwrap(),
        None,
        "no deleted record comes back"
    );
}
/// A small deterministic generator, so a failure replays exactly.
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) % n
    }
}

type Stack = Ordered<Store, Task, Due>;

fn open_stack(path: &Path) -> Stack {
    Ordered::try_new(Store::open_segments(path, small()).unwrap()).unwrap()
}

fn assert_matches(stack: &Stack, oracle: &BTreeMap<u32, Task>, step: usize) {
    let mut ids = stack.all_ids();
    ids.sort_unstable();
    assert_eq!(
        ids,
        oracle.keys().copied().collect::<Vec<_>>(),
        "step {step}"
    );
    for (id, want) in oracle {
        assert_eq!(
            stack.try_get(*id).unwrap().as_ref(),
            Some(want),
            "step {step}: {id}"
        );
    }
    let mut seen = BTreeMap::new();
    stack
        .for_each_overlaid(&mut |task| {
            seen.insert(task.id, task);
            Ok(())
        })
        .unwrap();
    assert_eq!(&seen, oracle, "step {step}: for_each_overlaid");
    for list in 0..4u8 {
        let mut got = FilterEq::<Task, List>::filter_eq(stack, &list);
        got.sort_unstable();
        let want: Vec<u32> = oracle
            .values()
            .filter(|t| t.list == list)
            .map(|t| t.id)
            .collect();
        assert_eq!(got, want, "step {step}: list {list}");
    }
    let mut by_due: Vec<(i64, u32)> = oracle.values().map(|t| (t.due, t.id)).collect();
    by_due.sort_unstable();
    assert_eq!(
        PageBy::<Task, Due>::page_by(stack, None, usize::MAX),
        by_due.into_iter().map(|(_, id)| id).collect::<Vec<_>>(),
        "step {step}: page_by"
    );
}

#[test]
fn paged_t1_a_generated_sequence_matches_the_oracle() {
    let path = path_in("segstore_t1");
    drop(Store::create_segments(&path, small()).unwrap());
    let mut stack = open_stack(&path);
    let mut oracle: BTreeMap<u32, Task> = BTreeMap::new();
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    let mut next = 0u32;
    let (mut reopens, mut compactions) = (0, 0);
    for step in 0..1_500 {
        let live: Vec<u32> = oracle.keys().copied().collect();
        let roll = rng.below(100);
        if live.is_empty() || roll < 35 {
            let task = task(next, 0);
            next += 1;
            oracle.insert(task.id, task.clone());
            stack.insert(task).unwrap();
        } else if roll < 60 {
            let id = live[rng.below(live.len() as u64) as usize];
            let version = rng.below(1_000) as u32 + 1;
            oracle.insert(id, task(id, version));
            stack.replace(task(id, version)).unwrap();
        } else if roll < 78 {
            let id = live[rng.below(live.len() as u64) as usize];
            oracle.remove(&id);
            stack.delete(id).unwrap();
        } else if roll < 92 {
            let id = live[rng.below(live.len() as u64) as usize];
            let rank = rng.below(10_000) as i64;
            if let Some(task) = oracle.get_mut(&id) {
                task.rank = rank;
            }
            UpdateField::<Task, Rank>::update(&mut stack, id, rank).unwrap();
        } else if roll < 96 {
            stack.compact().unwrap();
            compactions += 1;
        } else {
            drop(stack);
            stack = open_stack(&path);
            reopens += 1;
        }
        if step % 25 == 0 {
            assert_matches(&stack, &oracle, step);
        }
    }
    assert!(
        reopens > 10 && compactions > 10,
        "{reopens} reopens, {compactions} compactions"
    );
    assert_matches(&stack, &oracle, usize::MAX);
    drop(stack);
    assert_matches(&open_stack(&path), &oracle, usize::MAX);
}

#[test]
fn a_misdirected_key_is_corrupt_never_another_body() {
    let path = path_in("segstore_misdirect");
    let mut store = Store::create_segments(&path, small()).unwrap();
    for id in 0..5 {
        store.insert(task(id, 0)).unwrap();
    }
    store.replace(task(2, 1)).unwrap();
    // Another id's entry.
    store.inner.misdirect_body(&1, Some(&3));
    assert!(matches!(
        store.try_get(1),
        Err(DurabilityError::Corrupt { .. })
    ));
    drop(store);
    let mut store = Store::open_segments(&path, small()).unwrap();
    // The same id's entry, expected at a lower seq than it carries: what a
    // key-directory value pointing at an older version looks like.
    store.inner.misdirect_body(&2, None);
    assert!(matches!(
        store.try_get(2),
        Err(DurabilityError::Corrupt { .. })
    ));
    assert!(store.is_poisoned());
    assert!(matches!(
        store.delete(0),
        Err(DeleteError::Durability(DurabilityError::Poisoned { .. }))
    ));
}

#[cfg(feature = "test-support")]
mod faults {
    use super::*;
    use crate::test_support::{arm_fault, Fault};

    /// `<path>.<suffix>`, beside the slot file at `path`.
    fn sibling(path: &Path, suffix: &str) -> std::path::PathBuf {
        let mut name = path.as_os_str().to_owned();
        name.push(format!(".{suffix}"));
        name.into()
    }

    #[test]
    fn a_read_crc_failure_reaches_the_caller_and_the_next_write_is_poisoned() {
        let path = path_in("segstore_fault_readcrc");
        let mut store = Store::create_segments(&path, small()).unwrap();
        store.insert(task(1, 0)).unwrap();
        let stack = GenericProductionStore::new(Ordered::<_, Task, Due>::try_new(store).unwrap());
        arm_fault(Fault::ReadCrc);
        assert!(matches!(
            stack.try_get::<Task>(1),
            Err(DurabilityError::Corrupt { .. })
        ));
        assert!(matches!(
            stack.replace(task(1, 1)),
            Err(ReplaceError::Durability(DurabilityError::Poisoned { .. }))
        ));
    }

    #[test]
    fn a_failed_append_is_clean_and_the_store_keeps_working() {
        let path = path_in("segstore_fault_prefix");
        let mut store = Store::create_segments(&path, small()).unwrap();
        store.insert(task(1, 0)).unwrap();
        arm_fault(Fault::SegmentWritePrefix(9));
        assert!(matches!(
            store.insert(task(2, 0)),
            Err(InsertError::Durability(DurabilityError::Io(_)))
        ));
        assert_eq!(store.try_get(2).unwrap(), None, "nothing half-inserted");
        store.insert(task(2, 0)).unwrap();
        drop(store);
        let store = Store::open_segments(&path, small()).unwrap();
        assert_eq!(store.try_get(2).unwrap(), Some(task(2, 0)));
    }

    #[test]
    fn a_failed_sync_poisons_with_outcome_unknown() {
        let path = path_in("segstore_fault_sync");
        let mut store = Store::create_segments(&path, small()).unwrap();
        store.insert(task(1, 0)).unwrap();
        arm_fault(Fault::SegmentSync);
        assert!(matches!(
            store.insert(task(2, 0)),
            Err(InsertError::Durability(DurabilityError::Poisoned { .. }))
        ));
        assert!(store.is_poisoned());
        assert_eq!(
            store.try_get(1).unwrap(),
            Some(task(1, 0)),
            "reads keep working"
        );
    }

    #[test]
    fn close_never_flushes_the_slots_ahead_of_unsynced_segment_data() {
        let path = path_in("segstore_fault_close_order");
        let mut store = Store::create_segments(&path, small()).unwrap();
        store.insert(task(1, 0)).unwrap();
        store.defer_sync();
        store.insert(task(2, 0)).unwrap();
        // Deferred segment data whose sync will now fail: a failed read
        // poisons the heap, so the segment sync in close refuses.
        arm_fault(Fault::ReadCrc);
        assert!(store.try_get(1).is_err());
        arm_fault(Fault::SlotFlush);
        assert!(matches!(
            store.close(),
            Err(DurabilityError::Poisoned { .. })
        ));
        assert!(
            crate::test_support::take_fault(|fault| fault == Fault::SlotFlush).is_some(),
            "close flushed the slots before the segment data was durable"
        );
        assert!(!sibling(&path, "hint-000001").exists(), "no close hint");
    }

    #[test]
    fn close_installs_its_hint_only_after_the_segment_sync_succeeds() {
        let path = path_in("segstore_fault_close_sync");
        let mut store = Store::create_segments(&path, small()).unwrap();
        store.defer_sync();
        store.insert(task(1, 0)).unwrap();
        arm_fault(Fault::SegmentSync);
        assert!(matches!(
            store.close(),
            Err(DurabilityError::Poisoned { .. })
        ));
        assert!(!sibling(&path, "hint-000001").exists(), "no close hint");

        let path = path_in("segstore_fault_close_flush");
        let mut store = Store::create_segments(&path, small()).unwrap();
        store.defer_sync();
        store.insert(task(1, 0)).unwrap();
        arm_fault(Fault::SlotFlush);
        assert!(matches!(store.close(), Err(DurabilityError::Io(_))));
        assert!(!sibling(&path, "hint-000001").exists(), "no close hint");

        let path = path_in("segstore_fault_close_ok");
        let mut store = Store::create_segments(&path, small()).unwrap();
        store.defer_sync();
        store.insert(task(1, 0)).unwrap();
        store.close().unwrap();
        assert!(
            sibling(&path, "hint-000001").exists(),
            "a clean close hints"
        );
    }

    /// Every segment compaction may pick is still on disk.
    #[track_caller]
    fn assert_accounted_segments_exist(path: &Path, store: &Store) {
        let on_disk = segment_files(path);
        for number in store.accounted_segments() {
            let name = format!(
                "{}.seg-{number:06}",
                path.file_name().unwrap().to_string_lossy()
            );
            assert!(
                on_disk.contains(&name),
                "segment {number} is accounted for but gone: {on_disk:?}"
            );
        }
    }

    #[test]
    fn after_a_failed_unlink_directory_sync_flush_and_compaction_make_progress() {
        let path = path_in("segstore_fault_dirsync");
        let mut store = Store::create_segments(&path, small()).unwrap();
        for id in 0..400 {
            store.insert(task(id, 0)).unwrap();
        }
        for id in (0..400).filter(|id| id % 3 != 0) {
            store.replace(task(id, 1)).unwrap();
        }
        store.seal_active_segment().unwrap();
        // The first compacted segment is unlinked, but the directory sync
        // that makes the unlink durable fails once.
        arm_fault(Fault::SkipDirSync);
        assert!(matches!(store.compact(), Err(DurabilityError::Io(_))));
        assert!(!store.is_poisoned());
        assert_accounted_segments_exist(&path, &store);
        // Without reopening: the flush retries the directory sync, and
        // compaction then moves on instead of picking the gone segment.
        store.flush().unwrap();
        store.compact().unwrap();
        // New dead segments are compacted as usual.
        for id in 0..400 {
            store.replace(task(id, 2)).unwrap();
        }
        store.seal_active_segment().unwrap();
        let report = store.compact().unwrap();
        assert!(report.segments_compacted > 0, "{report:?}");
        assert_accounted_segments_exist(&path, &store);
        let want = |id: u32| task(id, 2);
        for id in 0..400 {
            assert_eq!(store.try_get(id).unwrap(), Some(want(id)), "id {id}");
        }
        store.close().unwrap();
        let store = Store::open_segments(&path, small()).unwrap();
        for id in 0..400 {
            assert_eq!(store.try_get(id).unwrap(), Some(want(id)), "reopened {id}");
        }
    }

    #[test]
    fn a_compaction_interrupted_after_copying_leaves_equal_seq_copies_that_resolve() {
        let path = path_in("segstore_fault_orphan");
        let mut store = Store::create_segments(&path, small()).unwrap();
        for id in 0..400 {
            store.insert(task(id, 0)).unwrap();
        }
        // Two thirds of the first segments go dead, so compaction has live
        // entries to copy forward.
        for id in (0..400).filter(|id| id % 3 != 0) {
            store.replace(task(id, 1)).unwrap();
        }
        store.seal_active_segment().unwrap();
        // The copies land, then the sync before the old segment's removal
        // fails: both copies of each moved entry, at one seq, survive.
        arm_fault(Fault::SegmentSync);
        assert!(store.compact().is_err());
        drop(store);
        let store = Store::open_segments(&path, small()).unwrap();
        for id in 0..400 {
            let version = u32::from(id % 3 != 0);
            assert_eq!(
                store.try_get(id).unwrap(),
                Some(task(id, version)),
                "id {id}"
            );
        }
    }

    #[test]
    fn a_slot_append_failing_after_the_segment_put_poisons_until_reopen() {
        let path = path_in("segstore_fault_insert_after_put");
        let mut store = Store::create_segments(&path, small()).unwrap();
        store.insert(task(1, 0)).unwrap();
        arm_fault(Fault::InsertAfterLog);
        assert!(matches!(
            store.insert(task(2, 0)),
            Err(InsertError::Durability(DurabilityError::Poisoned { .. }))
        ));
        assert!(store.is_poisoned());
        assert!(matches!(
            store.insert(task(3, 0)),
            Err(InsertError::Durability(DurabilityError::Poisoned { .. }))
        ));
        assert!(matches!(
            store.replace(task(1, 1)),
            Err(ReplaceError::Durability(DurabilityError::Poisoned { .. }))
        ));
        drop(store);

        // Reopen reconciles the logged body with a fresh slot.
        let mut store = Store::open_segments(&path, small()).unwrap();
        assert!(!store.is_poisoned());
        assert_eq!(store.try_get(2).unwrap(), Some(task(2, 0)));
        assert_eq!(store.try_get(3).unwrap(), None);
        store.insert(task(3, 0)).unwrap();
    }

    #[test]
    fn a_failed_read_stops_an_ordered_re_key_before_the_slot_changes() {
        let path = path_in("segstore_fault_ordered_update");
        let mut store = Store::create_segments(&path, small()).unwrap();
        store.insert(task(1, 0)).unwrap();
        let mut stack = Ordered::<_, Task, Rank>::try_new(store).unwrap();
        arm_fault(Fault::ReadCrc);
        assert_eq!(
            UpdateField::<Task, Rank>::update(&mut stack, 1, -5),
            Err(NotFound(1))
        );
        drop(stack);
        let store = Store::open_segments(&path, small()).unwrap();
        assert_eq!(
            store.try_get(1).unwrap(),
            Some(task(1, 0)),
            "the slot kept its value"
        );
    }

    #[test]
    fn a_poisoned_store_refuses_a_field_update() {
        let path = path_in("segstore_fault_poisoned_update");
        let mut store = Store::create_segments(&path, small()).unwrap();
        store.insert(task(1, 0)).unwrap();
        arm_fault(Fault::ReadCrc);
        assert!(store.try_get(1).is_err());
        assert!(store.is_poisoned());
        assert_eq!(
            UpdateField::<Task, Rank>::update(&mut store, 1, -5),
            Err(NotFound(1))
        );
        assert_eq!(store.try_get(1).unwrap(), Some(task(1, 0)));
    }
}

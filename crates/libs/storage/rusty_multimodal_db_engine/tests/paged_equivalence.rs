//! PAGED-T1 on the map layout (paged-records design §13, phase 2): one
//! generated operation sequence runs against a durable stack and a plain
//! in-memory oracle (a map of records, queried by brute force), with
//! reopens, compactions, field updates and deletes mixed in. After every
//! step, every query and every index matches the oracle, including after
//! each reopen, when every layer is rebuilt through the new fallible pass
//! (`ForEachRecord::for_each_overlaid`, `from_inner`, `try_new`).
//!
//! Phase 3 runs the same sequence against a segment store; the oracle and
//! the checks stay as they are.

use rusty_multimodal_db_engine::durability::DurabilityError;
use rusty_multimodal_db_engine::generic::mmap_scanned::MmapScanned;
use rusty_multimodal_db_engine::generic::query::{
    AllIds, Compact, Delete, FilterEq, ForEachRecord, Insert, PageBy, Replace, ScanField,
    TryGetById, UpdateField,
};
use rusty_multimodal_db_engine::generic::store::Ordered;
use rusty_multimodal_db_engine::generic::traits::{
    IndexedField, OrderedField, Record, ScannableField, SchemaTag,
};
use rusty_multimodal_db_engine::generic::{GenericMmapStore, GenericProductionStore};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Task {
    id: Uuid,
    group: u8,
    score: i64,
    rank: i64,
    priority: i64,
    title: String,
}

impl Record for Task {
    type Id = Uuid;
    fn id(&self) -> Uuid {
        self.id
    }
}

impl SchemaTag for Task {
    const SCHEMA_TAG: &'static str = "paged_equivalence::Task";
}

struct Group;
impl IndexedField<Group> for Task {
    type IndexValue = u8;
    fn indexed_value(&self) -> &u8 {
        &self.group
    }
}

/// The core's own slot-backed field.
struct Score;
impl ScannableField<Score> for Task {
    type ScanValue = i64;
    fn scannable_value(&self) -> i64 {
        self.score
    }
    fn set_scannable_value(&mut self, value: i64) {
        self.score = value;
    }
}

/// A second slot-backed field, in an `MmapScanned` layer: its updates
/// reach a read only through that layer's overlay.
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

struct Priority;
impl OrderedField<Priority> for Task {
    type Key = i64;
    fn order_key(&self) -> i64 {
        self.priority
    }
}

type Core = GenericMmapStore<Task, Group, Score>;
type Stack = Ordered<MmapScanned<Core, Task, Rank>, Task, Priority>;

fn rank_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".rank.mmap");
    PathBuf::from(name)
}

fn create(path: &Path, records: Vec<Task>) -> Result<Stack, DurabilityError> {
    let core = Core::create(records, path)?;
    let ranked = MmapScanned::<_, Task, Rank>::create_from_inner(core, &rank_path(path))?;
    Ordered::try_new(ranked)
}

fn reopen(path: &Path) -> Result<Stack, DurabilityError> {
    let core = Core::open_portable(path)?;
    let ranked = MmapScanned::<_, Task, Rank>::open_from_inner(core, &rank_path(path))?;
    Ordered::try_new(ranked)
}

/// A small deterministic generator, so a failure replays exactly.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        // xorshift64*
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }

    fn task(&mut self, id: Uuid) -> Task {
        Task {
            id,
            group: self.below(4) as u8,
            score: self.below(1000) as i64,
            rank: self.below(1000) as i64,
            priority: self.below(50) as i64,
            title: format!("task {}", self.below(1_000_000)),
        }
    }
}

/// Every query the stack answers, compared with brute force over the
/// oracle.
fn assert_matches(stack: &Stack, oracle: &BTreeMap<Uuid, Task>, absent: &[Uuid], step: usize) {
    let mut ids = stack.all_ids();
    ids.sort();
    assert_eq!(
        ids,
        oracle.keys().copied().collect::<Vec<_>>(),
        "step {step}: all_ids"
    );
    for (id, task) in oracle {
        assert_eq!(
            stack.try_get(*id).unwrap().as_ref(),
            Some(task),
            "step {step}: try_get {id}"
        );
    }
    for id in absent {
        assert_eq!(
            stack.try_get(*id).unwrap(),
            None,
            "step {step}: absent {id}"
        );
    }

    let mut seen = BTreeMap::new();
    stack
        .for_each_overlaid(&mut |task| {
            assert!(seen.insert(task.id, task).is_none(), "each record once");
            Ok(())
        })
        .unwrap();
    assert_eq!(&seen, oracle, "step {step}: for_each_overlaid");

    for group in 0..4u8 {
        let mut got = FilterEq::<Task, Group>::filter_eq(stack, &group);
        got.sort();
        let want: Vec<Uuid> = oracle
            .values()
            .filter(|task| task.group == group)
            .map(|task| task.id)
            .collect();
        assert_eq!(got, want, "step {step}: filter_eq group {group}");
    }

    let mut ranks = ScanField::<Task, Rank>::scan(stack);
    ranks.sort_unstable();
    let mut want_ranks: Vec<i64> = oracle.values().map(|task| task.rank).collect();
    want_ranks.sort_unstable();
    assert_eq!(ranks, want_ranks, "step {step}: scan rank");

    let mut by_priority: Vec<(i64, Uuid)> = oracle
        .values()
        .map(|task| (task.priority, task.id))
        .collect();
    by_priority.sort();
    let want_page: Vec<Uuid> = by_priority.iter().map(|(_, id)| *id).collect();
    assert_eq!(
        PageBy::<Task, Priority>::page_by(stack, None, usize::MAX),
        want_page,
        "step {step}: page_by priority"
    );
}

#[test]
fn a_generated_sequence_matches_the_oracle_across_reopens_and_compactions() {
    let dir = std::env::temp_dir().join(format!(
        "rusty_multimodal_db_engine_paged_t1_{}",
        std::process::id()
    ));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("tasks.mmap");

    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    let mut next_id = 1u128;
    let mut fresh = |rng: &mut Rng| {
        let id = Uuid::from_u128(next_id);
        next_id += 1;
        rng.task(id)
    };
    let initial: Vec<Task> = (0..20).map(|_| fresh(&mut rng)).collect();
    let mut oracle: BTreeMap<Uuid, Task> =
        initial.iter().map(|task| (task.id, task.clone())).collect();
    let mut stack = create(&path, initial).unwrap();
    // Ids that never existed, plus every deleted id as it goes.
    let mut absent = vec![Uuid::from_u128(u128::MAX), Uuid::from_u128(u128::MAX - 1)];
    let (mut reopens, mut compactions) = (0, 0);

    for step in 0..400 {
        let live: Vec<Uuid> = oracle.keys().copied().collect();
        let pick = |rng: &mut Rng| live[rng.below(live.len() as u64) as usize];
        match rng.below(100) {
            0..=29 => {
                let task = fresh(&mut rng);
                oracle.insert(task.id, task.clone());
                stack.insert(task).unwrap();
            }
            30..=49 if !live.is_empty() => {
                let id = pick(&mut rng);
                let mut task = rng.task(id);
                task.title = format!("replaced at {step}");
                oracle.insert(id, task.clone());
                stack.replace(task).unwrap();
            }
            50..=64 if !live.is_empty() => {
                let id = pick(&mut rng);
                oracle.remove(&id);
                stack.delete(id).unwrap();
                absent.push(id);
            }
            65..=84 if !live.is_empty() => {
                let id = pick(&mut rng);
                let rank = rng.below(1000) as i64;
                if let Some(task) = oracle.get_mut(&id) {
                    task.rank = rank;
                }
                UpdateField::<Task, Rank>::update(&mut stack, id, rank).unwrap();
            }
            85..=92 => {
                stack.compact().unwrap();
                compactions += 1;
            }
            _ => {
                drop(stack);
                stack = reopen(&path).unwrap();
                reopens += 1;
            }
        }
        assert_matches(&stack, &oracle, &absent, step);
    }
    assert!(
        reopens > 5 && compactions > 5,
        "{reopens} reopens, {compactions} compactions"
    );

    drop(stack);
    assert_matches(&reopen(&path).unwrap(), &oracle, &absent, usize::MAX);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn replace_with_old_returns_the_replaced_version_and_refuses_a_missing_id() {
    let dir = std::env::temp_dir().join(format!(
        "rusty_multimodal_db_engine_paged_rwo_{}",
        std::process::id()
    ));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("tasks.mmap");
    let mut rng = Rng(7);
    let first = rng.task(Uuid::from_u128(1));
    let store = GenericProductionStore::new(create(&path, vec![first.clone()]).unwrap());
    store
        .update::<Task, Rank>(first.id, 4242)
        .expect("rank update");
    let mut newer = rng.task(first.id);
    newer.title = "newer".into();

    let old = store.replace_with_old(newer.clone()).unwrap();
    assert_eq!(
        old.rank, 4242,
        "the old version as reads saw it, overlay included"
    );
    assert_eq!(old.title, first.title);
    assert_eq!(store.try_get::<Task>(first.id).unwrap(), Some(newer));

    let missing = rng.task(Uuid::from_u128(99));
    assert!(matches!(
        store.replace_with_old(missing),
        Err(rusty_multimodal_db_engine::generic::ReplaceError::NotFound(
            _
        ))
    ));
    let mut count = 0;
    store
        .for_each_overlaid::<Task>(&mut |_| {
            count += 1;
            Ok(())
        })
        .unwrap();
    assert_eq!(count, 1);
    drop(store);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn an_error_from_the_callback_stops_the_pass_and_is_returned() {
    let dir = std::env::temp_dir().join(format!(
        "rusty_multimodal_db_engine_paged_stop_{}",
        std::process::id()
    ));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    let mut rng = Rng(11);
    let tasks: Vec<Task> = (1..=5).map(|n| rng.task(Uuid::from_u128(n))).collect();
    let stack = create(&dir.join("tasks.mmap"), tasks).unwrap();
    let mut calls = 0;
    let result = stack.for_each_overlaid(&mut |_| {
        calls += 1;
        Err(DurabilityError::Io(std::io::Error::other("stop")))
    });
    assert!(matches!(result, Err(DurabilityError::Io(_))));
    assert_eq!(calls, 1);
    drop(stack);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn in_memory_layers_built_from_the_inner_pass_match_the_slice_constructors() {
    use rusty_multimodal_db_engine::generic::query::GetById;
    use rusty_multimodal_db_engine::generic::store::{BaseStore, Indexed, Scanned};
    let mut rng = Rng(3);
    let tasks: Vec<Task> = (1..=30).map(|n| rng.task(Uuid::from_u128(n))).collect();

    let from_slice = Scanned::<_, Task, Rank>::new(
        Indexed::<_, Task, Group>::new(BaseStore::new(tasks.clone()), &tasks),
        &tasks,
    );
    let from_inner = Scanned::<_, Task, Rank>::from_inner(
        Indexed::<_, Task, Group>::from_inner(BaseStore::new(tasks.clone())).unwrap(),
    )
    .unwrap();
    for group in 0..4u8 {
        let mut a = FilterEq::<Task, Group>::filter_eq(&from_slice, &group);
        let mut b = FilterEq::<Task, Group>::filter_eq(&from_inner, &group);
        a.sort();
        b.sort();
        assert_eq!(a, b, "group {group}");
    }

    // The layer's own overlay reaches both fallible paths.
    let mut layered = from_inner;
    let id = tasks[0].id;
    UpdateField::<Task, Rank>::update(&mut layered, id, -1).unwrap();
    assert_eq!(layered.try_get(id).unwrap().map(|t| t.rank), Some(-1));
    assert_eq!(layered.get(id).map(|t| t.rank), Some(-1));
    let mut overlaid = None;
    layered
        .for_each_overlaid(&mut |task| {
            if task.id == id {
                overlaid = Some(task.rank);
            }
            Ok(())
        })
        .unwrap();
    assert_eq!(overlaid, Some(-1));

    let ordered =
        Ordered::<_, Task, Priority>::try_new(BaseStoreWithIds::new(tasks.clone())).unwrap();
    let mut want: Vec<(i64, Uuid)> = tasks.iter().map(|t| (t.priority, t.id)).collect();
    want.sort();
    assert_eq!(
        PageBy::<Task, Priority>::page_by(&ordered, None, usize::MAX),
        want.into_iter().map(|(_, id)| id).collect::<Vec<_>>()
    );
}

/// `Ordered::try_new` needs only `ForEachRecord`; this minimal store has
/// nothing else, which shows the constructor asks for no more.
struct BaseStoreWithIds(Vec<Task>);

impl BaseStoreWithIds {
    fn new(tasks: Vec<Task>) -> Self {
        Self(tasks)
    }
}

impl ForEachRecord<Task> for BaseStoreWithIds {
    fn for_each_overlaid(
        &self,
        f: &mut dyn FnMut(Task) -> Result<(), DurabilityError>,
    ) -> Result<(), DurabilityError> {
        self.0.iter().cloned().try_for_each(f)
    }
}

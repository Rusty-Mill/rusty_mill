//! Map-layout baselines for paged-records gates PAGED-G2, G3 and G4
//! (design §12). PAGED-G1 (writes) is `vs_sqlite`; the open time of the
//! server's `Memory` stack with full-text is `rusty_multimodal_db`'s
//! `paged_gate_memory_open` example, since that stack lives there.
//!
//! - **G2 reads:** `get` by id over records with 1 KiB bodies, the page
//!   cache dropped before every round (`posix_fadvise(DONTNEED)`, Linux
//!   only; elsewhere rounds are warm and say so). SQLite is the
//!   comparator. The map layout holds every body in RAM, so its row is a
//!   reference only and cannot be run with a working set larger than RAM.
//! - **G3 open:** a clean open of a `rusty_tick`-shaped stack (the core and
//!   two `Ordered` layers) at each size.
//! - **G4 RAM:** resident memory after opening a store of 1 KiB bodies with
//!   two indexes (an equality index and an `Ordered` layer), measured in a
//!   fresh child process so building the data set does not count.
//!
//! ```text
//! cargo bench -p rusty_multimodal_db_engine --bench paged_gates
//! ```
//!
//! | Variable           | Default        | Gate run                         |
//! |--------------------|----------------|----------------------------------|
//! | `PAGED_GATES`      | `g2,g3,g4`     | same                             |
//! | `PAGED_G2_RECORDS` | `20000`        | more bytes than RAM (SQLite only) |
//! | `PAGED_G2_STORES`  | `map,sqlite`   | `sqlite` (phase 3 adds `segments`) |
//! | `PAGED_G2_GETS`    | `5000`         | `10000`                          |
//! | `PAGED_G3_SIZES`   | `15000`        | `15000,1000000`                  |
//! | `PAGED_G4_RECORDS` | `20000`        | `1000000`                        |
//! | `PAGED_RUNS`       | `1`            | `5`                              |
//! | `PAGED_BENCH_DIR`  | OS temp dir    | a directory on a real disk       |
//!
//! [`StoreKind`] is the parameter phase 3 extends with the segment store.

#[path = "gate_support/mod.rs"]
mod gate_support;

use std::path::Path;
use std::process::Command;
use std::time::Instant;

use gate_support::{
    dir_bytes, drop_page_cache, env_count, env_list, env_words, machine_line, median, rss_bytes,
    scratch,
};
use rusqlite::{params, Connection};
use rusty_multimodal_db_engine::generic::query::GetById;
use rusty_multimodal_db_engine::generic::store::Ordered;
use rusty_multimodal_db_engine::generic::traits::{
    IndexedField, OrderedField, Record, ScannableField, SchemaTag,
};
use rusty_multimodal_db_engine::generic::GenericMmapStore;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Set in the child process G4 measures in: the store directory to open.
const G4_CHILD: &str = "PAGED_G4_CHILD_DIR";
const BODY_BYTES: usize = 1024;
const LISTS: u64 = 20;

/// A task with a body of `BODY_BYTES` (G2, G4) or a short one (G3).
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Task {
    id: Uuid,
    list_id: Uuid,
    title: String,
    body: String,
    sort_order: i64,
    due_ms: i64,
}

impl Record for Task {
    type Id = Uuid;
    fn id(&self) -> Uuid {
        self.id
    }
}

impl SchemaTag for Task {
    const SCHEMA_TAG: &'static str = "bench::paged_gates::Task@1";
}

struct ByList;
impl IndexedField<ByList> for Task {
    type IndexValue = Uuid;
    fn indexed_value(&self) -> &Uuid {
        &self.list_id
    }
}

struct SortOrder;
impl ScannableField<SortOrder> for Task {
    type ScanValue = i64;
    fn scannable_value(&self) -> i64 {
        self.sort_order
    }
    fn set_scannable_value(&mut self, value: i64) {
        self.sort_order = value;
    }
}
impl OrderedField<SortOrder> for Task {
    type Key = i64;
    fn order_key(&self) -> i64 {
        self.sort_order
    }
}

struct DueAt;
impl OrderedField<DueAt> for Task {
    type Key = i64;
    fn order_key(&self) -> i64 {
        self.due_ms
    }
}

type Core = GenericMmapStore<Task, ByList, SortOrder>;
/// `rusty_tick`'s shape: the core under two sorted indexes.
type TickStack = Ordered<Ordered<Core, Task, SortOrder>, Task, DueAt>;
/// G4's shape: the core's equality index plus one sorted index.
type TwoIndexStack = Ordered<Core, Task, DueAt>;

fn id(i: u64) -> Uuid {
    Uuid::from_u128(u128::from(i) + 1)
}

fn task(i: u64, body_bytes: usize) -> Task {
    let seed = format!("task {i}: buy groceries, milk, eggs, bread, coffee; ");
    let body: String = seed.chars().cycle().take(body_bytes).collect();
    Task {
        id: id(i),
        list_id: Uuid::from_u128(u128::from(i % LISTS) + 1_000_000),
        title: format!("task {i}"),
        body,
        sort_order: (i * 1_000) as i64,
        due_ms: 1_790_000_000_000 + ((i * 7_919) % 1_000_000) as i64,
    }
}

fn tasks(n: u64, body_bytes: usize) -> Vec<Task> {
    (0..n).map(|i| task(i, body_bytes)).collect()
}

/// A deterministic scattered order over `0..n`.
fn scattered(i: u64, n: u64) -> u64 {
    (i.wrapping_mul(7_919).wrapping_add(13)) % n
}

/// The store a gate measures. Phase 3 adds `Segments` here.
#[derive(Clone, Copy)]
enum StoreKind {
    Map,
    Sqlite,
}

impl StoreKind {
    fn name(self) -> &'static str {
        match self {
            StoreKind::Map => "map",
            StoreKind::Sqlite => "sqlite",
        }
    }

    fn parse(word: &str) -> Self {
        match word {
            "map" => StoreKind::Map,
            "sqlite" => StoreKind::Sqlite,
            other => panic!("unknown store {other:?}"),
        }
    }
}

// ---- G2 ---------------------------------------------------------------

fn g2(runs: usize) {
    let n = env_count("PAGED_G2_RECORDS", 20_000) as u64;
    let gets = env_count("PAGED_G2_GETS", 5_000) as u64;
    let stores: Vec<StoreKind> = env_words("PAGED_G2_STORES", &["map", "sqlite"])
        .iter()
        .map(|word| StoreKind::parse(word))
        .collect();
    println!(
        "\nG2 reads: {n} records, {BODY_BYTES} B bodies, {gets} gets per round, {runs} round(s)"
    );
    println!(
        "{:<7} {:>10} {:>9} {:>6}",
        "store", "µs/get", "disk MiB", "cold"
    );
    for store in stores {
        let dir = scratch("paged_gates", &format!("g2_{}", store.name()));
        let (per_get, cold) = match store {
            StoreKind::Map => g2_map(&dir, n, gets, runs),
            StoreKind::Sqlite => g2_sqlite(&dir, n, gets, runs),
        };
        println!(
            "{:<7} {:>10.2} {:>9} {:>6}",
            store.name(),
            per_get,
            dir_bytes(&dir) / (1024 * 1024),
            if cold { "yes" } else { "no" }
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}

fn g2_map(dir: &Path, n: u64, gets: u64, runs: usize) -> (f64, bool) {
    let path = dir.join("tasks");
    drop(Core::create(tasks(n, BODY_BYTES), &path).expect("create"));
    let mut cold = true;
    let rounds: Vec<f64> = (0..runs)
        .map(|_| {
            cold &= drop_page_cache(dir);
            let store = Core::open_portable(&path).expect("open");
            let start = Instant::now();
            for i in 0..gets {
                std::hint::black_box(store.get(id(scattered(i, n))).expect("present"));
            }
            start.elapsed().as_secs_f64() * 1e6 / gets as f64
        })
        .collect();
    (median(&rounds), cold)
}

fn g2_sqlite(dir: &Path, n: u64, gets: u64, runs: usize) -> (f64, bool) {
    let path = dir.join("tasks.db");
    {
        let conn = Connection::open(&path).expect("open");
        conn.execute_batch(
            "PRAGMA journal_mode = WAL; PRAGMA synchronous = OFF;
             CREATE TABLE tasks (id BLOB PRIMARY KEY, list_id BLOB NOT NULL, title TEXT NOT NULL,
                 body TEXT NOT NULL, sort_order INTEGER NOT NULL, due_ms INTEGER NOT NULL);
             CREATE INDEX tasks_by_list ON tasks (list_id);",
        )
        .expect("schema");
        let mut i = 0;
        while i < n {
            conn.execute_batch("BEGIN").expect("begin");
            {
                let mut insert = conn
                    .prepare_cached("INSERT INTO tasks VALUES (?1, ?2, ?3, ?4, ?5, ?6)")
                    .expect("prepare");
                for j in i..(i + 10_000).min(n) {
                    let t = task(j, BODY_BYTES);
                    insert
                        .execute(params![
                            t.id.as_bytes(),
                            t.list_id.as_bytes(),
                            t.title,
                            t.body,
                            t.sort_order,
                            t.due_ms
                        ])
                        .expect("insert");
                }
            }
            conn.execute_batch("COMMIT").expect("commit");
            i += 10_000;
        }
        conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
            .expect("checkpoint");
    }
    let mut cold = true;
    let rounds: Vec<f64> = (0..runs)
        .map(|_| {
            cold &= drop_page_cache(dir);
            let conn = Connection::open(&path).expect("open");
            let mut get = conn
                .prepare_cached("SELECT body FROM tasks WHERE id = ?1")
                .expect("prepare");
            let start = Instant::now();
            for i in 0..gets {
                let body: String = get
                    .query_row([id(scattered(i, n)).as_bytes()], |row| row.get(0))
                    .expect("present");
                std::hint::black_box(body);
            }
            start.elapsed().as_secs_f64() * 1e6 / gets as f64
        })
        .collect();
    (median(&rounds), cold)
}

// ---- G3 ---------------------------------------------------------------

fn g3(runs: usize) {
    let sizes = env_list("PAGED_G3_SIZES", &[15_000u64]);
    println!(
        "\nG3 open: rusty_tick-shaped stack (core + two Ordered), median of {runs} clean open(s)"
    );
    println!(
        "{:>9} {:<6} {:>9} {:>9}",
        "records", "store", "open ms", "disk MiB"
    );
    for n in sizes {
        let dir = scratch("paged_gates", &format!("g3_{n}"));
        let path = dir.join("tasks");
        drop(Core::create(tasks(n, 80), &path).expect("create"));
        // One open folds nothing here, but run it once so every timed
        // open is the same clean open.
        drop(open_tick(&path));
        let opens: Vec<f64> = (0..runs)
            .map(|_| {
                let start = Instant::now();
                let stack = open_tick(&path);
                std::hint::black_box(stack.get(id(0)).expect("present"));
                start.elapsed().as_secs_f64() * 1e3
            })
            .collect();
        println!(
            "{:>9} {:<6} {:>9.2} {:>9}",
            n,
            StoreKind::Map.name(),
            median(&opens),
            dir_bytes(&dir) / (1024 * 1024)
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}

fn open_tick(path: &Path) -> TickStack {
    Ordered::new(Ordered::new(Core::open_portable(path).expect("open")))
}

// ---- G4 ---------------------------------------------------------------

fn g4(runs: usize) {
    let n = env_count("PAGED_G4_RECORDS", 20_000) as u64;
    println!(
        "\nG4 RAM: {n} records, {BODY_BYTES} B bodies, equality index + Ordered, fresh process"
    );
    let dir = scratch("paged_gates", "g4");
    drop(Core::create(tasks(n, BODY_BYTES), &dir.join("tasks")).expect("create"));
    let exe = std::env::current_exe().expect("current exe");
    let samples: Vec<(f64, f64)> = (0..runs)
        .filter_map(|_| {
            let output = Command::new(&exe)
                .env(G4_CHILD, &dir)
                .output()
                .expect("run G4 child");
            let text = String::from_utf8_lossy(&output.stdout);
            let mut fields = text.split_whitespace().map(|f| f.parse::<f64>().ok());
            match (fields.next().flatten(), fields.next().flatten()) {
                (Some(before), Some(after)) => Some((before, after)),
                _ => None,
            }
        })
        .collect();
    if samples.is_empty() {
        println!("RSS is not available on this platform");
    } else {
        let before = median(&samples.iter().map(|s| s.0).collect::<Vec<_>>());
        let after = median(&samples.iter().map(|s| s.1).collect::<Vec<_>>());
        println!(
            "{:<6} {:>12} {:>12} {:>12}",
            "store", "RSS MiB", "base MiB", "B/record"
        );
        println!(
            "{:<6} {:>12.1} {:>12.1} {:>12.0}",
            StoreKind::Map.name(),
            after / 1_048_576.0,
            before / 1_048_576.0,
            (after - before) / n as f64
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The G4 child: print RSS before and after opening the store, in bytes.
fn g4_child(dir: &Path) {
    let before = rss_bytes();
    let stack: TwoIndexStack = Ordered::new(Core::open_portable(&dir.join("tasks")).expect("open"));
    std::hint::black_box(stack.get(id(0)));
    let after = rss_bytes();
    if let (Some(before), Some(after)) = (before, after) {
        println!("{before} {after}");
    }
}

fn main() {
    if let Some(dir) = std::env::var_os(G4_CHILD) {
        g4_child(Path::new(&dir));
        return;
    }
    let gates = env_words("PAGED_GATES", &["g2", "g3", "g4"]);
    let runs = env_count("PAGED_RUNS", 1).max(1);
    println!("machine: {}", machine_line());
    for gate in &gates {
        match gate.as_str() {
            "g2" => g2(runs),
            "g3" => g3(runs),
            "g4" => g4(runs),
            other => panic!("PAGED_GATES: unknown gate {other:?}"),
        }
    }
}

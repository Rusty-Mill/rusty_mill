//! Design review Tranche 5: the engine against SQLite, the workspace's two
//! storage stacks, at matched durability. Also the write-side harness for
//! paged-records gate PAGED-G1 (design §12): insert, replace and delete
//! must be no slower on a segment store than on the map layout.
//!
//! `rusty_tick` and `remind_me` store records in [`GenericMmapStore`];
//! nexus, meshed, inventory and the rest use SQLite (bundled, WAL mode).
//! Each runs the same task-shaped workload: `n` inserts, `n` whole-record
//! replaces, `n` gets by id, `n / 2` deletes, then two reopens. Three
//! durability levels, set so both stores make the same promise when a
//! write returns:
//!
//! | Level     | Promise                  | Engine                           | SQLite (WAL)                      |
//! |-----------|--------------------------|----------------------------------|-----------------------------------|
//! | `sync`    | on disk                  | default: log fsync per write     | `synchronous=FULL`, autocommit    |
//! | `group`   | on disk every `GROUP`    | `defer_sync`, `commit` per group | `FULL`, one transaction per group |
//! | `no-sync` | survives a process crash | `defer_sync`, never committed    | `synchronous=OFF`, autocommit     |
//!
//! The engine keeps every record in memory and indexes by list; SQLite
//! reads pages on demand, with an index on `list_id` to match. Prints
//! microseconds per operation, two reopen times (the first folds the
//! writes since the last open) and bytes on disk. Each cell is the median
//! of `VS_SQLITE_RUNS` runs.
//!
//! ```text
//! cargo bench -p rusty_multimodal_db_engine --bench vs_sqlite
//! ```
//!
//! Knobs (all optional; comma-separated lists):
//!
//! | Variable          | Default            | Gate run (PAGED-G1)        |
//! |-------------------|--------------------|----------------------------|
//! | `VS_SQLITE_SIZES` | `10000,100000`     | `10000,100000,1000000`     |
//! | `VS_SQLITE_LEVELS`| `sync,group,no-sync` | same                     |
//! | `VS_SQLITE_STORES`| `map,sqlite`       | `map` (phase 3 adds `segments`) |
//! | `VS_SQLITE_RUNS`  | `1`                | `5`                        |
//! | `PAGED_BENCH_DIR` | the OS temp dir    | a directory on a real disk |
//!
//! [`StoreKind`] is the parameter phase 3 extends with the segment store,
//! so the workload and the table stay as they are.

#[path = "gate_support/mod.rs"]
mod gate_support;

use std::path::Path;
use std::time::Instant;

use gate_support::{dir_bytes, env_count, env_list, env_words, machine_line, median, scratch};
use rusqlite::{params, Connection};
use rusty_multimodal_db_engine::generic::query::GetById;
use rusty_multimodal_db_engine::generic::store::GroupCommit;
use rusty_multimodal_db_engine::generic::traits::{
    IndexedField, Record, ScannableField, SchemaTag,
};
use rusty_multimodal_db_engine::generic::GenericMmapStore;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

const DEFAULT_SIZES: [u64; 2] = [10_000, 100_000];
const GROUP: u64 = 100;
const LISTS: u64 = 20;

/// A `rusty_tick`-shaped task: about 150 bytes encoded.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Task {
    id: Uuid,
    list_id: Uuid,
    title: String,
    notes: String,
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
    const SCHEMA_TAG: &'static str = "bench::vs_sqlite::Task@1";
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

type Store = GenericMmapStore<Task, ByList, SortOrder>;

fn task(i: u64, version: u64) -> Task {
    Task {
        id: id(i),
        list_id: Uuid::from_u128(u128::from(i % LISTS) + 1_000_000),
        title: format!("task {i} revision {version}: buy groceries"),
        notes: format!("{version}: milk, eggs, bread, coffee, apples and a newspaper"),
        sort_order: (i * 1_000 + version) as i64,
        due_ms: 1_790_000_000_000 + (i * 60_000) as i64,
    }
}

fn id(i: u64) -> Uuid {
    Uuid::from_u128(u128::from(i) + 1)
}

/// Visits `0..n` in a scattered but deterministic order: the stride is
/// prime and coprime to every size here.
fn scattered(i: u64, n: u64) -> u64 {
    (i * 7_919) % n
}

/// How many records the delete phase removes: the first half of the
/// scattered order, so the reopens still find the other half.
fn deletes(n: u64) -> u64 {
    n / 2
}

/// A record the delete phase keeps, for the reopen's read.
fn kept(n: u64) -> u64 {
    scattered(n - 1, n)
}

#[derive(Clone, Copy, PartialEq)]
enum Level {
    Sync,
    Group,
    NoSync,
}

impl Level {
    fn name(self) -> &'static str {
        match self {
            Level::Sync => "sync",
            Level::Group => "group",
            Level::NoSync => "no-sync",
        }
    }

    fn parse(word: &str) -> Self {
        match word {
            "sync" => Level::Sync,
            "group" => Level::Group,
            "no-sync" | "nosync" => Level::NoSync,
            other => panic!("VS_SQLITE_LEVELS: unknown level {other:?}"),
        }
    }
}

/// The store a run measures. Phase 3 adds `Segments` here.
#[derive(Clone, Copy)]
enum StoreKind {
    /// Today's `GenericMmapStore`: every body in RAM.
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
            "map" | "engine" => StoreKind::Map,
            "sqlite" => StoreKind::Sqlite,
            other => panic!("VS_SQLITE_STORES: unknown store {other:?}"),
        }
    }

    fn run(self, dir: &Path, level: Level, n: u64) -> Row {
        match self {
            StoreKind::Map => engine(dir, level, n),
            StoreKind::Sqlite => sqlite(dir, level, n),
        }
    }
}

#[derive(Clone, Copy)]
struct Row {
    insert_us: f64,
    replace_us: f64,
    get_us: f64,
    delete_us: f64,
    /// The first reopen, which folds the writes since the last open.
    reopen_ms: f64,
    /// A second reopen, with nothing left to fold.
    again_ms: f64,
    bytes: u64,
}

impl Row {
    /// The median of each column over `rows`.
    fn median_of(rows: &[Row]) -> Row {
        let column = |f: fn(&Row) -> f64| median(&rows.iter().map(f).collect::<Vec<_>>());
        Row {
            insert_us: column(|r| r.insert_us),
            replace_us: column(|r| r.replace_us),
            get_us: column(|r| r.get_us),
            delete_us: column(|r| r.delete_us),
            reopen_ms: column(|r| r.reopen_ms),
            again_ms: column(|r| r.again_ms),
            bytes: column(|r| r.bytes as f64) as u64,
        }
    }
}

fn per_op(start: Instant, n: u64) -> f64 {
    start.elapsed().as_secs_f64() * 1e6 / n as f64
}

fn millis(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1e3
}

fn engine(dir: &Path, level: Level, n: u64) -> Row {
    let path = dir.join("tasks");
    let mut store = Store::create(Vec::new(), &path).expect("create");
    let start = Instant::now();
    engine_writes(&mut store, level, n, |store, i| {
        store.insert(task(i, 0)).expect("insert")
    });
    let insert_us = per_op(start, n);
    let start = Instant::now();
    engine_writes(&mut store, level, n, |store, i| {
        store.replace(task(scattered(i, n), 1)).expect("replace")
    });
    let replace_us = per_op(start, n);
    let start = Instant::now();
    for i in 0..n {
        std::hint::black_box(store.get(id(scattered(i, n))).expect("present"));
    }
    let get_us = per_op(start, n);
    let start = Instant::now();
    engine_writes(&mut store, level, deletes(n), |store, i| {
        store.delete(id(scattered(i, n))).expect("delete")
    });
    let delete_us = per_op(start, deletes(n));
    drop(store);
    let reopen = || {
        let start = Instant::now();
        let store = Store::open_portable(&path).expect("reopen");
        std::hint::black_box(store.get(id(kept(n))).expect("present"));
        millis(start)
    };
    let reopen_ms = reopen();
    let again_ms = reopen();
    Row {
        insert_us,
        replace_us,
        get_us,
        delete_us,
        reopen_ms,
        again_ms,
        bytes: dir_bytes(dir),
    }
}

/// Runs `n` writes under `level`'s sync policy. A `no-sync` store is never
/// committed: dropping it leaves its writes to the OS, as SQLite's
/// `synchronous=OFF` does.
fn engine_writes(store: &mut Store, level: Level, n: u64, mut write: impl FnMut(&mut Store, u64)) {
    if level != Level::Sync {
        store.defer_sync();
    }
    for i in 0..n {
        write(store, i);
        if level == Level::Group && (i + 1) % GROUP == 0 {
            store.commit().expect("commit");
            store.defer_sync();
        }
    }
    if level == Level::Group {
        store.commit().expect("commit");
    }
}

const GET: &str = "SELECT * FROM tasks WHERE id = ?1";

fn sqlite(dir: &Path, level: Level, n: u64) -> Row {
    let path = dir.join("tasks.db");
    let conn = open_sqlite(&path, level);
    conn.execute_batch(
        "CREATE TABLE tasks (id BLOB PRIMARY KEY, list_id BLOB NOT NULL, title TEXT NOT NULL,
             notes TEXT NOT NULL, sort_order INTEGER NOT NULL, due_ms INTEGER NOT NULL);
         CREATE INDEX tasks_by_list ON tasks (list_id);",
    )
    .expect("schema");
    let insert = "INSERT INTO tasks VALUES (?1, ?2, ?3, ?4, ?5, ?6)";
    let start = Instant::now();
    sqlite_writes(&conn, level, n, |statement_conn, i| {
        execute_task(statement_conn, insert, &task(i, 0))
    });
    let insert_us = per_op(start, n);
    let replace = "UPDATE tasks SET list_id = ?2, title = ?3, notes = ?4, sort_order = ?5, \
                   due_ms = ?6 WHERE id = ?1";
    let start = Instant::now();
    sqlite_writes(&conn, level, n, |statement_conn, i| {
        execute_task(statement_conn, replace, &task(scattered(i, n), 1))
    });
    let replace_us = per_op(start, n);
    let start = Instant::now();
    {
        let mut get = conn.prepare_cached(GET).expect("prepare");
        for i in 0..n {
            let row = get.query_row([id(scattered(i, n)).as_bytes()], read_task);
            std::hint::black_box(row.expect("present"));
        }
    }
    let get_us = per_op(start, n);
    let start = Instant::now();
    sqlite_writes(&conn, level, deletes(n), |statement_conn, i| {
        let mut delete = statement_conn
            .prepare_cached("DELETE FROM tasks WHERE id = ?1")
            .expect("prepare");
        delete
            .execute([id(scattered(i, n)).as_bytes()])
            .expect("delete");
    });
    let delete_us = per_op(start, deletes(n));
    drop(conn);
    let reopen = || {
        let start = Instant::now();
        let conn = open_sqlite(&path, level);
        let row = conn.query_row(GET, [id(kept(n)).as_bytes()], read_task);
        std::hint::black_box(row.expect("present"));
        millis(start)
    };
    let reopen_ms = reopen();
    let again_ms = reopen();
    Row {
        insert_us,
        replace_us,
        get_us,
        delete_us,
        reopen_ms,
        again_ms,
        bytes: dir_bytes(dir),
    }
}

fn open_sqlite(path: &Path, level: Level) -> Connection {
    let conn = Connection::open(path).expect("open");
    let synchronous = if level == Level::NoSync {
        "OFF"
    } else {
        "FULL"
    };
    let pragmas = format!("PRAGMA journal_mode = WAL; PRAGMA synchronous = {synchronous};");
    conn.execute_batch(&pragmas).expect("pragmas");
    conn
}

fn execute_task(conn: &Connection, sql: &str, t: &Task) {
    let mut statement = conn.prepare_cached(sql).expect("prepare");
    let values = params![
        t.id.as_bytes(),
        t.list_id.as_bytes(),
        t.title,
        t.notes,
        t.sort_order,
        t.due_ms
    ];
    statement.execute(values).expect("write");
}

/// Runs `n` writes under `level`: autocommit, or one transaction per
/// `GROUP`.
fn sqlite_writes(conn: &Connection, level: Level, n: u64, mut write: impl FnMut(&Connection, u64)) {
    for i in 0..n {
        if level == Level::Group && i % GROUP == 0 {
            conn.execute_batch("BEGIN").expect("begin");
        }
        write(conn, i);
        if level == Level::Group && ((i + 1) % GROUP == 0 || i + 1 == n) {
            conn.execute_batch("COMMIT").expect("commit");
        }
    }
}

fn read_task(row: &rusqlite::Row<'_>) -> rusqlite::Result<Task> {
    let uuid = |bytes: Vec<u8>| Uuid::from_slice(&bytes).unwrap_or_default();
    Ok(Task {
        id: uuid(row.get(0)?),
        list_id: uuid(row.get(1)?),
        title: row.get(2)?,
        notes: row.get(3)?,
        sort_order: row.get(4)?,
        due_ms: row.get(5)?,
    })
}

fn main() {
    let sizes = env_list("VS_SQLITE_SIZES", &DEFAULT_SIZES);
    let levels: Vec<Level> = env_words("VS_SQLITE_LEVELS", &["sync", "group", "no-sync"])
        .iter()
        .map(|word| Level::parse(word))
        .collect();
    let stores: Vec<StoreKind> = env_words("VS_SQLITE_STORES", &["map", "sqlite"])
        .iter()
        .map(|word| StoreKind::parse(word))
        .collect();
    let runs = env_count("VS_SQLITE_RUNS", 1).max(1);

    println!("machine: {}", machine_line());
    println!(
        "task records over {LISTS} lists, groups of {GROUP}; µs per operation, median of {runs} run(s)"
    );
    println!(
        "{:>7} {:<8} {:<7} {:>9} {:>9} {:>7} {:>9} {:>10} {:>9} {:>9}",
        "records",
        "level",
        "store",
        "insert",
        "replace",
        "get",
        "delete",
        "reopen ms",
        "again ms",
        "disk KiB"
    );
    for &n in &sizes {
        for &level in &levels {
            for &store in &stores {
                let rows: Vec<Row> = (0..runs)
                    .map(|run| {
                        let dir = scratch(
                            "vs_sqlite",
                            &format!("{}_{}_{n}_{run}", store.name(), level.name()),
                        );
                        let row = store.run(&dir, level, n);
                        let _ = std::fs::remove_dir_all(&dir);
                        row
                    })
                    .collect();
                let row = Row::median_of(&rows);
                println!(
                    "{:>7} {:<8} {:<7} {:>9.2} {:>9.2} {:>7.2} {:>9.2} {:>10.2} {:>9.2} {:>9}",
                    n,
                    level.name(),
                    store.name(),
                    row.insert_us,
                    row.replace_us,
                    row.get_us,
                    row.delete_us,
                    row.reopen_ms,
                    row.again_ms,
                    row.bytes / 1024
                );
            }
        }
    }
}

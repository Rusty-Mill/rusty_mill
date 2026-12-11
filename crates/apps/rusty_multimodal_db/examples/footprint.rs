//! Paged-records phase M footprint tool (design §10, "Phase M method"): the
//! RAM and timing of one store, as one markdown row for `phase-m.md`.
//!
//! **Run it against a backup copy, never a live store.** `measure` appends
//! writes and compacts, so it changes the store it opens.
//!
//! ```text
//! # Make a store of a known shape (a separate process, so generating the
//! # records does not inflate the RSS the next command measures):
//! cargo run --release -p rusty_multimodal_db --example footprint -- \
//!     gen memory /tmp/fp/memories.mmap 15000
//! # Measure a copy of it:
//! cargo run --release -p rusty_multimodal_db --example footprint -- \
//!     measure memory /tmp/fp/memories.mmap
//! ```
//!
//! | Argument            | Meaning                                           | Default |
//! |---------------------|---------------------------------------------------|---------|
//! | `gen <kind> <path> <records> [body_bytes]` | write a fresh store          | body 1024 |
//! | `measure <kind> <path> [writes]` | measure an existing store      | writes 1000 |
//!
//! Kinds:
//!
//! - `core`: one `GenericMmapStore`, no layers.
//! - `memory`: the server `Memory` stack (edges + sorted index) plus a
//!   full-text index over content and tags, the remind-me shape. It opens any
//!   real `Memory` store, so a backup of a `Memory` consumer works as is.
//! - `tick`: the core under two `Ordered` layers, the `rusty_tick` shape. The
//!   record type is this tool's own `Task`, so it measures generated stores
//!   only; a consumer with its own record type needs that type's three steps
//!   added here.
//!
//! The row's RSS columns are `VmRSS` from `/proc/self/status` after each step
//! in one fresh process: baseline, the core open, the layers (the whole
//! `Memory` stack for `memory`), and full-text (`memory` only). `reopen` is the
//! clean open after `writes` appended records; `compact` is `compact()` on the
//! store those writes left behind. Linux only.
//!
//! Lives in the app crate because the `Memory` stack does.

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("footprint: reads VmRSS from /proc/self/status, so it runs on Linux only");
    std::process::exit(2);
}

#[cfg(target_os = "linux")]
fn main() {
    if let Err(message) = linux::run(std::env::args().skip(1).collect()) {
        eprintln!("footprint: {message}");
        std::process::exit(1);
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use rusty_multimodal_db::generic::memory::{
        create_memory_production_stack, open_memory_production_stack_portable, AccessCountField,
        CategoryField, Memory,
    };
    use rusty_multimodal_db::generic::query::{AllIds, Compact, GetById, Insert};
    use rusty_multimodal_db_engine::fulltext::FullTextIndex;
    use rusty_multimodal_db_engine::generic::store::Ordered;
    use rusty_multimodal_db_engine::generic::traits::{
        IndexedField, OrderedField, Record, ScannableField, SchemaTag,
    };
    use rusty_multimodal_db_engine::generic::GenericMmapStore;
    use serde::{Deserialize, Serialize};
    use std::path::Path;
    use std::time::Instant;
    use uuid::Uuid;

    type Fail = String;
    const MIB: f64 = 1024.0 * 1024.0;
    const DEFAULT_BODY: usize = 1024;
    const DEFAULT_WRITES: u64 = 1000;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Kind {
        Core,
        Memory,
        Tick,
    }

    impl Kind {
        fn parse(word: &str) -> Result<Self, Fail> {
            match word {
                "core" => Ok(Self::Core),
                "memory" => Ok(Self::Memory),
                "tick" => Ok(Self::Tick),
                other => Err(format!("unknown kind {other:?}: core, memory or tick")),
            }
        }
    }

    // ---- the tool's own record, shaped like a rusty_tick task ----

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
        const SCHEMA_TAG: &'static str = "example::footprint::Task@1";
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
    type TickStack = Ordered<Ordered<Core, Task, SortOrder>, Task, DueAt>;
    type MemoryCore = GenericMmapStore<Memory, CategoryField, AccessCountField>;

    fn id(i: u64) -> Uuid {
        Uuid::from_u128(u128::from(i) + 1)
    }

    fn filler(i: u64, bytes: usize) -> String {
        format!("record {i}: buy groceries, milk, eggs, bread, coffee; ")
            .chars()
            .cycle()
            .take(bytes)
            .collect()
    }

    fn task(i: u64, body_bytes: usize) -> Task {
        Task {
            id: id(i),
            list_id: Uuid::from_u128(u128::from(i % 20) + 1_000_000),
            title: format!("task {i}"),
            body: filler(i, body_bytes),
            sort_order: (i * 1_000) as i64,
            due_ms: 1_790_000_000_000 + ((i * 7_919) % 1_000_000) as i64,
        }
    }

    fn memory(i: u64, body_bytes: usize) -> Memory {
        Memory {
            id: id(i),
            content: filler(i, body_bytes),
            category: ["general", "decision", "fact", "reference"][(i % 4) as usize].to_owned(),
            tags: vec![format!("project-{}", i % 50), "rusty_mill".to_owned()],
            source: "manual".to_owned(),
            metadata_json: "{}".to_owned(),
            created_at_unix_ms: 1_790_000_000_000 + i as i64,
            updated_at_unix_ms: 1_790_000_000_000 + ((i * 7_919) % 1_000_000) as i64,
            memory_type: "fact".to_owned(),
            status: "active".to_owned(),
            sensitive: false,
            access_count: 0,
            deleted_at_unix_ms: 0,
            node_id: String::new(),
        }
    }

    // ---- measurement ----

    /// `VmRSS` in bytes.
    fn rss() -> Result<u64, Fail> {
        let status = std::fs::read_to_string("/proc/self/status")
            .map_err(|e| format!("read /proc/self/status: {e}"))?;
        let kib = status
            .lines()
            .find_map(|line| line.strip_prefix("VmRSS:"))
            .and_then(|rest| rest.split_whitespace().next())
            .and_then(|n| n.parse::<u64>().ok())
            .ok_or("no VmRSS line in /proc/self/status")?;
        Ok(kib * 1024)
    }

    /// Bytes in the regular files directly beside the slot file (the store's
    /// own files: records, logs, edge blob, manifest).
    fn disk_bytes(path: &Path) -> Result<u64, Fail> {
        let dir = path.parent().ok_or("store path has no parent directory")?;
        let entries = std::fs::read_dir(dir).map_err(|e| format!("read {dir:?}: {e}"))?;
        let stem = path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or("store path is not UTF-8")?;
        Ok(entries
            .filter_map(Result::ok)
            .filter(|e| e.file_name().to_string_lossy().starts_with(stem))
            .filter_map(|e| e.metadata().ok())
            .filter(std::fs::Metadata::is_file)
            .map(|m| m.len())
            .sum())
    }

    #[derive(Default)]
    struct Row {
        records: usize,
        disk: u64,
        base: u64,
        core: u64,
        layers: Option<u64>,
        fulltext: Option<u64>,
        writes: u64,
        reopen_ms: f64,
        compact_ms: f64,
    }

    fn mib(bytes: u64) -> String {
        format!("{:.1}", bytes as f64 / MIB)
    }

    fn opt_mib(bytes: Option<u64>) -> String {
        bytes.map_or_else(|| "-".to_owned(), mib)
    }

    fn print_row(kind: &str, row: &Row) {
        println!(
            "| kind | records | disk MiB | RSS base MiB | RSS core MiB | RSS layers MiB | RSS full-text MiB | reopen after {} writes ms | compact ms |",
            row.writes
        );
        println!("|---|---|---|---|---|---|---|---|---|");
        println!(
            "| {kind} | {} | {} | {} | {} | {} | {} | {:.1} | {:.1} |",
            row.records,
            mib(row.disk),
            mib(row.base),
            mib(row.core),
            opt_mib(row.layers),
            opt_mib(row.fulltext),
            row.reopen_ms,
            row.compact_ms
        );
    }

    fn timed<T>(f: impl FnOnce() -> T) -> (T, f64) {
        let start = Instant::now();
        let value = f();
        (value, start.elapsed().as_secs_f64() * 1e3)
    }

    fn err<E: std::fmt::Display>(what: &'static str) -> impl Fn(E) -> Fail {
        move |e| format!("{what}: {e}")
    }

    // ---- per-kind steps ----

    fn gen_store(kind: Kind, path: &Path, records: u64, body: usize) -> Result<(), Fail> {
        if path.exists() {
            return Err(format!("{path:?} exists; gen writes a fresh store"));
        }
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(err("create dir"))?;
        }
        match kind {
            Kind::Memory => {
                let all = (0..records).map(|i| memory(i, body)).collect();
                drop(create_memory_production_stack(all, &[], path).map_err(err("create"))?);
            }
            Kind::Core | Kind::Tick => {
                let all = (0..records).map(|i| task(i, body)).collect();
                drop(Core::create(all, path).map_err(err("create"))?);
            }
        }
        Ok(())
    }

    fn index_all(stack: &impl AllIds<Memory>, get: impl Fn(Uuid) -> Option<Memory>) -> usize {
        let mut index = FullTextIndex::<Uuid, 2>::new();
        for id in stack.all_ids() {
            if let Some(m) = get(id) {
                index.upsert(id, [&m.content, &m.tags.join(" ")]);
            }
        }
        index.len()
    }

    fn measure(kind: Kind, path: &Path, writes: u64) -> Result<Row, Fail> {
        if !path.exists() {
            return Err(format!("{path:?} does not exist; run gen first"));
        }
        let mut row = Row {
            writes,
            base: rss()?,
            ..Row::default()
        };
        match kind {
            Kind::Core => {
                let core = Core::open_portable(path).map_err(err("open core"))?;
                row.core = rss()?;
                row.records = core.all_ids().len();
                drop(core);
            }
            Kind::Tick => {
                let core = Core::open_portable(path).map_err(err("open core"))?;
                row.core = rss()?;
                row.records = core.all_ids().len();
                let sorted = Ordered::<_, Task, SortOrder>::new(core);
                let stack: TickStack = Ordered::new(sorted);
                row.layers = Some(rss()?);
                drop(stack);
            }
            Kind::Memory => {
                // Core alone first, then the whole stack on a fresh open, so the
                // two RSS steps are not each other's cache.
                let core = MemoryCore::open_portable(path).map_err(err("open core"))?;
                row.core = rss()?;
                drop(core);
                let stack =
                    open_memory_production_stack_portable(path).map_err(err("open stack"))?;
                row.layers = Some(rss()?);
                row.records = index_all(&stack, |id| GetById::<Memory>::get(&stack, id));
                row.fulltext = Some(rss()?);
                drop(stack);
            }
        }
        append_and_time(kind, path, row.records as u64, &mut row)?;
        row.disk = disk_bytes(path)?;
        Ok(row)
    }

    /// Append `row.writes` new records, then time the clean reopen and the
    /// compaction of what those writes left.
    fn append_and_time(kind: Kind, path: &Path, first: u64, row: &mut Row) -> Result<(), Fail> {
        let range = first..first + row.writes;
        match kind {
            Kind::Memory => {
                let mut stack =
                    open_memory_production_stack_portable(path).map_err(err("open for writes"))?;
                for i in range {
                    stack
                        .insert(memory(i, DEFAULT_BODY))
                        .map_err(err("insert"))?;
                }
                drop(stack);
                let (opened, ms) = timed(|| open_memory_production_stack_portable(path));
                row.reopen_ms = ms;
                let mut stack = opened.map_err(err("reopen"))?;
                let (done, ms) = timed(|| stack.compact());
                row.compact_ms = ms;
                done.map_err(err("compact"))?;
            }
            Kind::Core | Kind::Tick => {
                let mut core = Core::open_portable(path).map_err(err("open for writes"))?;
                for i in range {
                    core.insert(task(i, DEFAULT_BODY)).map_err(err("insert"))?;
                }
                drop(core);
                let (opened, ms) = timed(|| Core::open_portable(path));
                row.reopen_ms = ms;
                let mut core = opened.map_err(err("reopen"))?;
                let (done, ms) = timed(|| core.compact());
                row.compact_ms = ms;
                done.map_err(err("compact"))?;
            }
        }
        Ok(())
    }

    pub fn run(args: Vec<String>) -> Result<(), Fail> {
        let usage = "usage: footprint gen <core|memory|tick> <path> <records> [body_bytes]\n       footprint measure <core|memory|tick> <path> [writes]";
        let word = |i: usize| args.get(i).map(String::as_str);
        let number = |i: usize, default: Option<u64>| -> Result<u64, Fail> {
            match (word(i), default) {
                (Some(s), _) => s
                    .replace('_', "")
                    .parse()
                    .map_err(|_| format!("not a number: {s:?}")),
                (None, Some(d)) => Ok(d),
                (None, None) => Err(usage.to_owned()),
            }
        };
        let (Some(verb), Some(kind), Some(path)) = (word(0), word(1), word(2)) else {
            return Err(usage.to_owned());
        };
        let kind_name = kind;
        let kind = Kind::parse(kind)?;
        let path = Path::new(path);
        match verb {
            "gen" => gen_store(
                kind,
                path,
                number(3, None)?,
                number(4, Some(DEFAULT_BODY as u64))? as usize,
            ),
            "measure" => {
                print_row(
                    kind_name,
                    &measure(kind, path, number(3, Some(DEFAULT_WRITES))?)?,
                );
                Ok(())
            }
            _ => Err(usage.to_owned()),
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// Every kind generates and measures a tiny store, so the tool cannot rot.
        #[test]
        fn every_kind_generates_and_measures() {
            for (kind, name) in [
                (Kind::Core, "core"),
                (Kind::Memory, "memory"),
                (Kind::Tick, "tick"),
            ] {
                let dir =
                    std::env::temp_dir().join(format!("footprint_{name}_{}", std::process::id()));
                let path = dir.join("store.mmap");
                let _ = std::fs::remove_dir_all(&dir);
                gen_store(kind, &path, 50, 64).unwrap();
                let row = measure(kind, &path, 5).unwrap();
                assert_eq!(row.records, 50, "{name}");
                assert!(row.base > 0 && row.core > 0 && row.disk > 0, "{name}");
                assert_eq!(row.layers.is_some(), kind != Kind::Core, "{name}");
                assert_eq!(row.fulltext.is_some(), kind == Kind::Memory, "{name}");
                let _ = std::fs::remove_dir_all(&dir);
            }
        }

        #[test]
        fn refuses_bad_input() {
            assert!(Kind::parse("sqlite").is_err());
            let missing = std::env::temp_dir().join("footprint_missing/none.mmap");
            assert!(measure(Kind::Core, &missing, 1).is_err());
            assert!(run(vec!["gen".into()]).is_err());
        }
    }
}

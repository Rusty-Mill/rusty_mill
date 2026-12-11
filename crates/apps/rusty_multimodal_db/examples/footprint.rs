//! Paged-records phase M footprint tool (design §10, "Phase M method"): the
//! RAM and timing of one store, as one markdown row for `phase-m.md`.
//!
//! `measure` never touches the store it is given: it copies the store's files
//! into an owner-only scratch directory, measures that copy (which includes
//! appending writes and compacting), and removes the directory afterwards.
//! It copies exactly the store's own files (never a sibling that shares the
//! name's prefix) and refuses symlinks. The input must be a quiescent backup
//! of a store: nothing may be writing it, and never a live one.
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

/// The gate benches' RSS and directory-size helpers, shared rather than copied.
#[cfg(target_os = "linux")]
#[path = "../../../libs/storage/rusty_multimodal_db_engine/benches/gate_support/mod.rs"]
mod gate_support;

#[cfg(target_os = "linux")]
mod linux {
    use super::gate_support::{dir_bytes, rss_bytes};
    use rusty_multimodal_db::generic::memory::{
        create_memory_production_stack, open_memory_production_stack_portable, AccessCountField,
        CategoryField, Memory, MemoryProductionStack, MEMORY_RELATION_LABELS,
    };
    use rusty_multimodal_db::generic::query::{AllIds, Compact, GetById, Insert};
    use rusty_multimodal_db_engine::fulltext::FullTextIndex;
    use rusty_multimodal_db_engine::generic::insert_log::log_path;
    use rusty_multimodal_db_engine::generic::record_blob::blob_path;
    use rusty_multimodal_db_engine::generic::store::Ordered;
    use rusty_multimodal_db_engine::generic::traits::{
        IndexedField, OrderedField, Record, ScannableField, SchemaTag,
    };
    use rusty_multimodal_db_engine::generic::GenericMmapStore;
    use serde::{Deserialize, Serialize};
    use std::ffi::OsString;
    use std::os::unix::fs::DirBuilderExt;
    use std::path::{Path, PathBuf};
    use std::time::Instant;
    use uuid::Uuid;

    type Fail = String;
    type Index = FullTextIndex<Uuid, 2>;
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

    /// Ids for the appended writes: a tagged range the generated records never use.
    fn appended_id(i: u64) -> Uuid {
        Uuid::from_u128((0xF007_F007u128 << 96) | u128::from(i))
    }

    fn filler(i: u64, bytes: usize) -> String {
        format!("record {i}: buy groceries, milk, eggs, bread, coffee; ")
            .chars()
            .cycle()
            .take(bytes)
            .collect()
    }

    fn task(id: Uuid, i: u64, body_bytes: usize) -> Task {
        Task {
            id,
            list_id: Uuid::from_u128(u128::from(i % 20) + 1_000_000),
            title: format!("task {i}"),
            body: filler(i, body_bytes),
            sort_order: (i * 1_000) as i64,
            due_ms: 1_790_000_000_000 + ((i * 7_919) % 1_000_000) as i64,
        }
    }

    fn memory(id: Uuid, i: u64, body_bytes: usize) -> Memory {
        Memory {
            id,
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

    // ---- a private directory this process created, and only it removes ----

    /// An owner-only (0700) directory made with one non-recursive `mkdir` (it
    /// fails if the name exists, even as a symlink), removed on drop. Nothing
    /// else is ever deleted.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(tag: &str) -> Result<Self, Fail> {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos());
            for attempt in 0..100u32 {
                let dir = std::env::temp_dir()
                    .join(format!("{tag}_{}_{nanos}_{attempt}", std::process::id()));
                match std::fs::DirBuilder::new().mode(0o700).create(&dir) {
                    Ok(()) => return Ok(Self(dir)),
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                    Err(e) => return Err(format!("create {dir:?}: {e}")),
                }
            }
            Err("could not create a fresh scratch directory".to_owned())
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            if let Err(e) = std::fs::remove_dir_all(&self.0) {
                eprintln!("footprint: could not remove {:?}: {e}", self.0);
            }
        }
    }

    /// The files a store of `kind` keeps beside its slot file, each by name
    /// derived from the engine's own path helpers, with whether it must exist.
    /// An exact list: a sibling that merely shares the slot file's prefix is
    /// not the store's.
    fn store_files(kind: Kind, slot: &Path) -> Vec<(PathBuf, bool)> {
        let mut files = vec![
            (slot.to_path_buf(), true),
            (blob_path(slot), true),
            (log_path(slot), false),
        ];
        if kind == Kind::Memory {
            let with_suffix = |suffix: &str| {
                let mut name: OsString = slot.as_os_str().to_owned();
                name.push(suffix);
                PathBuf::from(name)
            };
            let edges = with_suffix(&format!(".{}.edges", MEMORY_RELATION_LABELS[0]));
            files.push((log_path(&edges), false));
            files.push((edges, true));
            files.push((with_suffix(".relations"), true));
        }
        files
    }

    /// Copy exactly the store's own files into `into`, refusing anything that is
    /// not a regular file (symlinks are never followed), and return the copied
    /// slot file's path. The source must be a quiescent backup: nothing may be
    /// writing it while it is copied.
    fn copy_store(kind: Kind, src: &Path, into: &Path) -> Result<PathBuf, Fail> {
        let mut found = Vec::new();
        for (path, required) in store_files(kind, src) {
            match std::fs::symlink_metadata(&path) {
                Ok(m) if m.is_file() => found.push(path),
                Ok(_) => {
                    return Err(format!(
                        "{path:?} is not a regular file (symlinks are refused)"
                    ))
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound && !required => {}
                Err(e) => return Err(format!("{path:?}: {e}")),
            }
        }
        for path in &found {
            let name = path.file_name().ok_or("store file has no name")?;
            std::fs::copy(path, into.join(name)).map_err(err("copy"))?;
        }
        let slot = src.file_name().ok_or("store path has no file name")?;
        Ok(into.join(slot))
    }

    // ---- measurement ----

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Step {
        Baseline,
        Core,
        Layers,
        FullText,
    }

    /// What the process holds alive at the moment of a sample.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct Held {
        records: usize,
        index_docs: usize,
    }

    /// Reads RSS at a step. The real one is `/proc/self/status`; a test passes
    /// one that records the order and what was alive instead.
    type Sampler<'a> = &'a mut dyn FnMut(Step, Held) -> Result<u64, Fail>;

    fn real_sampler(_: Step, _: Held) -> Result<u64, Fail> {
        rss_bytes().ok_or_else(|| "no VmRSS in /proc/self/status".to_owned())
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

    fn build_index(stack: &MemoryProductionStack) -> Index {
        let mut index = Index::new();
        for id in stack.all_ids() {
            if let Some(m) = GetById::<Memory>::get(stack, id) {
                index.upsert(id, [&m.content, &m.tags.join(" ")]);
            }
        }
        index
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
                let all = (0..records).map(|i| memory(id(i), i, body)).collect();
                drop(create_memory_production_stack(all, &[], path).map_err(err("create"))?);
            }
            Kind::Core | Kind::Tick => {
                let all = (0..records).map(|i| task(id(i), i, body)).collect();
                drop(Core::create(all, path).map_err(err("create"))?);
            }
        }
        Ok(())
    }

    /// Open the store step by step, sampling RSS after each with everything
    /// opened so far still alive. Returns the record count and the samples.
    fn open_steps(kind: Kind, path: &Path, sample: Sampler) -> Result<Row, Fail> {
        let mut row = Row {
            base: sample(
                Step::Baseline,
                Held {
                    records: 0,
                    index_docs: 0,
                },
            )?,
            ..Row::default()
        };
        match kind {
            Kind::Core => {
                let core = Core::open_portable(path).map_err(err("open core"))?;
                row.records = core.all_ids().len();
                row.core = sample(
                    Step::Core,
                    Held {
                        records: row.records,
                        index_docs: 0,
                    },
                )?;
            }
            Kind::Tick => {
                let core = Core::open_portable(path).map_err(err("open core"))?;
                row.records = core.all_ids().len();
                row.core = sample(
                    Step::Core,
                    Held {
                        records: row.records,
                        index_docs: 0,
                    },
                )?;
                let stack: TickStack = Ordered::new(Ordered::new(core));
                row.layers = Some(sample(
                    Step::Layers,
                    Held {
                        records: row.records,
                        index_docs: 0,
                    },
                )?);
                drop(stack);
            }
            Kind::Memory => {
                let core = MemoryCore::open_portable(path).map_err(err("open core"))?;
                row.records = core.all_ids().len();
                row.core = sample(
                    Step::Core,
                    Held {
                        records: row.records,
                        index_docs: 0,
                    },
                )?;
                // The whole stack on a fresh open, so the two steps are not each
                // other's cache.
                drop(core);
                let stack =
                    open_memory_production_stack_portable(path).map_err(err("open stack"))?;
                row.layers = Some(sample(
                    Step::Layers,
                    Held {
                        records: row.records,
                        index_docs: 0,
                    },
                )?);
                let index = build_index(&stack);
                let held = Held {
                    records: row.records,
                    index_docs: index.len(),
                };
                row.fulltext = Some(sample(Step::FullText, held)?);
                drop((stack, index));
            }
        }
        Ok(row)
    }

    /// Append `writes` new records, check that exactly that many were added,
    /// then time the clean reopen and the compaction of what the writes left.
    fn write_reopen_compact(
        kind: Kind,
        path: &Path,
        writes: u64,
        row: &mut Row,
    ) -> Result<(), Fail> {
        let before = row.records;
        let expect = before + writes as usize;
        let check = |found: usize| -> Result<(), Fail> {
            if found == expect {
                return Ok(());
            }
            Err(format!(
                "{writes} writes left {found} records, expected {expect}"
            ))
        };
        match kind {
            Kind::Memory => {
                let mut stack =
                    open_memory_production_stack_portable(path).map_err(err("open for writes"))?;
                for i in 0..writes {
                    stack
                        .insert(memory(appended_id(i), i, DEFAULT_BODY))
                        .map_err(err("insert"))?;
                }
                drop(stack);
                let (opened, ms) = timed(|| open_memory_production_stack_portable(path));
                row.reopen_ms = ms;
                let mut stack = opened.map_err(err("reopen"))?;
                check(stack.all_ids().len())?;
                let (done, ms) = timed(|| stack.compact());
                row.compact_ms = ms;
                done.map_err(err("compact"))?;
            }
            Kind::Core | Kind::Tick => {
                let mut core = Core::open_portable(path).map_err(err("open for writes"))?;
                for i in 0..writes {
                    core.insert(task(appended_id(i), i, DEFAULT_BODY))
                        .map_err(err("insert"))?;
                }
                drop(core);
                let (opened, ms) = timed(|| Core::open_portable(path));
                row.reopen_ms = ms;
                let mut core = opened.map_err(err("reopen"))?;
                check(core.all_ids().len())?;
                let (done, ms) = timed(|| core.compact());
                row.compact_ms = ms;
                done.map_err(err("compact"))?;
            }
        }
        Ok(())
    }

    /// Measure a private copy of the store at `src`; `src` is only read.
    fn measure(kind: Kind, src: &Path, writes: u64, sample: Sampler) -> Result<Row, Fail> {
        let scratch = Scratch::new("footprint")?;
        let copy = copy_store(kind, src, &scratch.0)?;
        let disk = dir_bytes(&scratch.0);
        let mut row = open_steps(kind, &copy, sample)?;
        row.disk = disk;
        row.writes = writes;
        write_reopen_compact(kind, &copy, writes, &mut row)?;
        Ok(row)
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
        let (Some(verb), Some(kind_word), Some(path)) = (word(0), word(1), word(2)) else {
            return Err(usage.to_owned());
        };
        let kind = Kind::parse(kind_word)?;
        let path = Path::new(path);
        match verb {
            "gen" => gen_store(
                kind,
                path,
                number(3, None)?,
                number(4, Some(DEFAULT_BODY as u64))? as usize,
            ),
            "measure" => {
                let writes = number(3, Some(DEFAULT_WRITES))?;
                print_row(kind_word, &measure(kind, path, writes, &mut real_sampler)?);
                Ok(())
            }
            _ => Err(usage.to_owned()),
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// Every kind generates and measures a tiny store in the order the row
        /// reports, with the full-text index alive at its sample, and the
        /// supplied store is left exactly as it was.
        #[test]
        fn every_kind_measures_in_order_and_leaves_the_source_alone() {
            for (kind, name) in [
                (Kind::Core, "core"),
                (Kind::Memory, "memory"),
                (Kind::Tick, "tick"),
            ] {
                let dir = Scratch::new("footprint_test").unwrap();
                let path = dir.0.join("store.mmap");
                gen_store(kind, &path, 50, 64).unwrap();
                let before = dir_bytes(&dir.0);

                let mut seen = Vec::new();
                let row = measure(kind, &path, 5, &mut |step, held| {
                    seen.push((step, held));
                    Ok(1)
                })
                .unwrap();

                let steps: Vec<Step> = seen.iter().map(|(s, _)| *s).collect();
                let expected: &[Step] = match kind {
                    Kind::Core => &[Step::Baseline, Step::Core],
                    Kind::Tick => &[Step::Baseline, Step::Core, Step::Layers],
                    Kind::Memory => &[Step::Baseline, Step::Core, Step::Layers, Step::FullText],
                };
                assert_eq!(steps, expected, "{name}");
                assert_eq!(row.records, 50, "{name}");
                assert_eq!(row.disk, before, "{name}: disk is the copy of the source");
                assert_eq!(dir_bytes(&dir.0), before, "{name}: source untouched");
                let last = seen.last().unwrap().1;
                let docs = if kind == Kind::Memory { 50 } else { 0 };
                assert_eq!(last.index_docs, docs, "{name}: index alive at its sample");
            }
        }

        /// The copy takes exactly the store's files: an unrelated prefix sibling
        /// stays behind, a symlinked member is refused (never followed), the
        /// scratch directory is owner-only, and the source is not changed.
        #[test]
        fn copy_takes_only_the_stores_files_and_refuses_symlinks() {
            use std::os::unix::fs::{symlink, PermissionsExt};
            let src = Scratch::new("footprint_test").unwrap();
            let slot = src.0.join("store.mmap");
            gen_store(Kind::Memory, &slot, 10, 32).unwrap();
            std::fs::write(src.0.join("store.mmap.notes"), b"unrelated").unwrap();
            std::fs::write(src.0.join("store.mmap-old"), b"unrelated").unwrap();
            let listing = |dir: &Path| {
                let mut names: Vec<_> = std::fs::read_dir(dir)
                    .unwrap()
                    .map(|e| e.unwrap().file_name())
                    .collect();
                names.sort();
                names
            };
            let before = (listing(&src.0), dir_bytes(&src.0));

            let into = Scratch::new("footprint_test").unwrap();
            let mode = std::fs::metadata(&into.0).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o700, "scratch is owner-only");
            copy_store(Kind::Memory, &slot, &into.0).unwrap();
            let copied = listing(&into.0);
            assert!(!copied.iter().any(|n| n.to_string_lossy().contains("notes")));
            assert!(!copied.iter().any(|n| n.to_string_lossy().ends_with("-old")));
            assert_eq!(
                copied.len(),
                4,
                "slot, records, edges, manifest: {copied:?}"
            );

            // A symlink where a store file belongs is refused and copies nothing.
            let secret = src.0.join("secret");
            std::fs::write(&secret, b"outside the store").unwrap();
            symlink(&secret, src.0.join("store.mmap.inserts")).unwrap();
            let refused = Scratch::new("footprint_test").unwrap();
            assert!(copy_store(Kind::Memory, &slot, &refused.0).is_err());
            assert!(listing(&refused.0).is_empty(), "nothing copied on refusal");

            std::fs::remove_file(src.0.join("store.mmap.inserts")).unwrap();
            std::fs::remove_file(&secret).unwrap();
            assert_eq!(
                (listing(&src.0), dir_bytes(&src.0)),
                before,
                "source unchanged"
            );
        }

        #[test]
        fn scratch_dirs_are_distinct_and_remove_only_themselves() {
            let a = Scratch::new("footprint_test").unwrap();
            let b = Scratch::new("footprint_test").unwrap();
            assert_ne!(a.0, b.0);
            let kept = b.0.clone();
            drop(a);
            assert!(kept.is_dir(), "dropping one scratch leaves the other");
        }

        #[test]
        fn refuses_bad_input() {
            assert!(Kind::parse("sqlite").is_err());
            let missing = std::env::temp_dir().join("footprint_missing/none.mmap");
            assert!(measure(Kind::Core, &missing, 1, &mut real_sampler).is_err());
            assert!(run(vec!["gen".into()]).is_err());
        }
    }
}

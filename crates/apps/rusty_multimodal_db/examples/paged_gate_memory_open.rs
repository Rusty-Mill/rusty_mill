//! Paged-records gate PAGED-G3 for the remind-me shape (design §12): the
//! clean-open time of the server's `Memory` stack
//! (`generic::memory::MemoryProductionStack`) plus a full-text index over
//! every memory's content and tags, the way the remind-me hub opens it.
//!
//! The `rusty_tick`-shaped half of G3, and G2 and G4, are the engine's
//! `paged_gates` bench; this one lives here because the `Memory` type does.
//! Baselines and how to run the gates:
//! `docs/design/paged-records/gates.md`.
//!
//! ```text
//! cargo run --release -p rusty_multimodal_db --example paged_gate_memory_open
//! ```
//!
//! | Variable            | Default  | Gate run          |
//! |---------------------|----------|-------------------|
//! | `PAGED_G3_SIZES`    | `15000`  | `15000,1000000`   |
//! | `PAGED_RUNS`        | `1`      | `5`               |
//! | `PAGED_BENCH_DIR`   | temp dir | a real disk       |
//!
//! Phase 3 adds the segment variant next to `open_map`.

use rusty_multimodal_db::durability::DurabilityError;
use rusty_multimodal_db::generic::memory::{
    create_memory_production_stack, open_memory_production_stack_portable, Memory,
    MemoryProductionStack,
};
use rusty_multimodal_db::generic::query::{AllIds, GetById};
use rusty_multimodal_db_engine::fulltext::FullTextIndex;
use std::path::{Path, PathBuf};
use std::time::Instant;
use uuid::Uuid;

/// Content and tags, the columns the hub indexes.
type Index = FullTextIndex<Uuid, 2>;

fn memory(i: u64) -> Memory {
    Memory {
        id: Uuid::from_u128(u128::from(i) + 1),
        content: format!(
            "memory {i}: the build on serv failed after the toolchain bump; \
             pinned the channel and reran the workspace tests, which passed"
        ),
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

fn env_list(name: &str, default: &[u64]) -> Vec<u64> {
    match std::env::var(name) {
        Ok(value) if !value.trim().is_empty() => value
            .split(',')
            .map(|item| {
                item.trim()
                    .replace('_', "")
                    .parse()
                    .unwrap_or_else(|_| panic!("{name}: cannot parse {item:?}"))
            })
            .collect(),
        _ => default.to_vec(),
    }
}

fn median(values: &[f64]) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let mid = sorted.len() / 2;
    if sorted.len() % 2 == 1 {
        sorted[mid]
    } else {
        (sorted[mid - 1] + sorted[mid]) / 2.0
    }
}

fn scratch(n: u64) -> PathBuf {
    let root = std::env::var_os("PAGED_BENCH_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let dir = root.join(format!("paged_gate_memory_{}_{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch dir");
    dir
}

/// Open the stack from its files and index every memory, as the hub does.
fn open_map(path: &Path) -> Result<(MemoryProductionStack, Index), DurabilityError> {
    let stack = open_memory_production_stack_portable(path)?;
    let mut index = Index::new();
    for id in stack.all_ids() {
        if let Some(memory) = stack.get(id) {
            let tags = memory.tags.join(" ");
            index.upsert(id, [&memory.content, &tags]);
        }
    }
    Ok((stack, index))
}

fn main() -> Result<(), DurabilityError> {
    let sizes = env_list("PAGED_G3_SIZES", &[15_000]);
    let runs = env_list("PAGED_RUNS", &[1])
        .first()
        .copied()
        .unwrap_or(1)
        .max(1);
    println!(
        "machine: {} {}, {} logical CPUs",
        std::env::consts::OS,
        std::env::consts::ARCH,
        std::thread::available_parallelism().map_or(0, |n| n.get())
    );
    println!(
        "G3 open: server Memory stack + full-text (content, tags), median of {runs} clean open(s)"
    );
    println!(
        "{:>9} {:<6} {:>9} {:>9}",
        "records", "store", "open ms", "docs"
    );
    for n in sizes {
        let dir = scratch(n);
        let path = dir.join("memories.mmap");
        drop(create_memory_production_stack(
            (0..n).map(memory).collect(),
            &[],
            &path,
        )?);
        drop(open_map(&path)?);
        let mut opens = Vec::with_capacity(runs as usize);
        let mut docs = 0;
        for _ in 0..runs {
            let start = Instant::now();
            let (stack, index) = open_map(&path)?;
            opens.push(start.elapsed().as_secs_f64() * 1e3);
            docs = index.len();
            drop((stack, index));
        }
        println!("{:>9} {:<6} {:>9.2} {:>9}", n, "map", median(&opens), docs);
        let _ = std::fs::remove_dir_all(&dir);
    }
    Ok(())
}

---
category: Added
changelog: rusty_multimodal_db_engine gains the paged-storage gate benches (PAGED-G1 to G4) with a store-kind parameter, and vs_sqlite gains a delete phase, configurable sizes and medians.
---
## 2026-11-29 - Paged records: gate bench harness

- **Added:** `benches/paged_gates.rs` in `rusty_multimodal_db_engine`: G2
  reads with the page cache dropped between rounds (Linux), G3 open time of a
  `rusty_tick`-shaped stack, and G4 resident memory measured in a fresh child
  process.
- **Added:** `examples/paged_gate_memory_open.rs` in `rusty_multimodal_db`:
  G3 open time of the server `Memory` stack plus a full-text index.
- **Changed:** `benches/vs_sqlite.rs` (G1) gains a delete phase, the median
  of `VS_SQLITE_RUNS` runs, and environment knobs for sizes, levels and
  stores; its defaults are unchanged.
- **Added:** `docs/design/paged-records/gates.md` with how to run every gate
  and smoke numbers.
- **Known limitations:** the reference baselines must come from a Linux
  machine and are not recorded yet. No bench runs in CI, and no new
  dependency was added.

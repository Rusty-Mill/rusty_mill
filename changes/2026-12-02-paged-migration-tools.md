---
category: Added
changelog: rusty_multimodal_db_engine gains migrate_to_segments and migrate_to_map, which copy a store between the map and segment body layouts under one held lock and verify it record for record (ADR-0139 phase 3b).
---
## 2026-12-02 - Paged records phase 3b: migration tools

- **Added:** `generic::migrate::{migrate_to_segments, migrate_to_map,
  MigrationReport}` (paged-records design §11). Each takes `<dst>.lock`
  first and holds that one lock until it returns, refuses a `dst` that has
  any file other than an empty lock left by an earlier run, rebuilds the
  core store in the target layout, copies every other file of the store
  (per-field slot files, edge blobs and logs, the label manifest) byte for
  byte, syncs every file and the directory, then reopens `dst` under the
  same lock and compares it with `src` record for record, overlaid slot
  values included. `migrate_to_segments` reads its map-layout `src` without
  writing anything; `migrate_to_map` opens its segment `src` with
  `open_segments` (so `<src>.lock` is held too) and closes it cleanly.
  Lock and `*.tmp` files are never copied.
- **Added:** crate-private `SegmentStore::create_locked` (takes ownership
  of a lock the caller holds) and `SegmentStore::reopen` (closes and
  re-runs open while keeping the lock), and a read-only
  `SlotFile::read_committed_pairs`.
- **Added:** PAGED-T7 in full, including another process's
  `open_segments(dst)` returning `Locked` at every step of a run in each
  direction, and a migrate, write, `migrate_to_map` round trip that keeps
  every post-cutover write.
- **Known limitations:** no consumer's migration command (phase 4), so the
  `src` writer exclusion and the journal checks remain the caller's. A
  verify mismatch is reported as `DurabilityError::Io` with kind
  `InvalidData`. A failed run leaves its partial `dst`, which the next run
  refuses until it is deleted.

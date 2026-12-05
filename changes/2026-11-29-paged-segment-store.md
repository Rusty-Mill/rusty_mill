---
category: Added
changelog: rusty_multimodal_db_engine gains an opt-in segment-backed record store (SegmentStore, create_segments/open_segments, per-segment compaction) for paged record storage (ADR-0139 phase 3a).
---
## 2026-11-29 - Paged records phase 3a: SegmentStore

- **Added:** `generic::segment_store::{SegmentStore, HeapOptions, SegmentStats}`.
  `SegmentStore::create_segments`/`open_segments` keep record bodies in
  log-structured segments with an in-RAM key directory; the slot files are
  unchanged. The store holds `<path>.lock` while it lives. It implements
  every store trait the map layout does except the infallible `GetById`, so
  every read through it is `TryGetById` (a compile-fail doc test pins this).
- **Added:** per-segment compaction (a sealed segment half dead, or the
  oldest once tombstones pass 10% of the heap), with `CompactionReport`
  gaining `segments_compacted` and `bytes_reclaimed`.
- **Added:** `DurabilityError` variants `Corrupt`, `Poisoned`,
  `NeedsMigration`, `LayoutMismatch`, `ForeignSegment`, `InvalidOptions`
  and `Locked`. `open`/`open_portable` on a segment store return
  `LayoutMismatch`; `open_segments` on a map store returns
  `NeedsMigration`.
- **Changed:** `CompactionReport` is `#[non_exhaustive]`; build one from
  `CompactionReport::default()`. Layer `Replace`/`Delete` (and `Ordered`'s
  re-keying update) read the old record through `TryGetById` instead of
  `GetById`, so they work over a segment store.
- **Added:** durability rules for the segment layout. `close` and `flush`
  sync segment data before flushing the slots and return the first error;
  `close` writes its hint only after both succeed. A `create_segments`
  that stopped after the first segment and before the slot file is
  finished by a retried create or by `open_segments`; a store whose
  segments hold entries but whose slot file is missing is refused with a
  recovery-required `NotFound` error, never reset. A slot file whose
  header never landed (empty or zero-filled) is rebuilt the same way, only
  beside an entry-free log. A slot append that fails after its segment put
  poisons the store until reopen, which reconciles the slot. A poisoned
  segment store refuses `UpdateField`, and `Ordered`'s re-keying update
  stops before the slot changes when its read fails; both report
  `NotFound`, which cannot carry the cause. After an unlink whose
  directory sync failed, compaction no longer picks the removed segment,
  and the next flush retries the sync without a reopen.
- **Added:** `test_support::Fault::ReadCrc`.
- **Known limitations:** opt-in only; no consumer uses it. Migration tools
  (#1648), server backup and metrics (#1649), the crash-writer segment mode
  (PAGED-T3), power-loss results (PAGED-T4) and the G1-G3 segment numbers
  are not in this change.

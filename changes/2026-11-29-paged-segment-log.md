---
category: Added
changelog: rusty_multimodal_db_engine gains the crate-private segment log for paged record storage (ADR-0139 phase 1), unused by any store yet.
---
## 2026-11-29 - Paged records phase 1: the segment log

- **Added:** `generic::segment_log` in `rusty_multimodal_db_engine`
  (crate-private): CRC-framed entries in `<path>.seg-NNNNNN` files, rollback
  of a failed write, poisoning on a failed truncate or sync, sealing with a
  hint file, clean close, the recovery rule at open, checked positional
  reads and durable segment removal (paged-records design §7.3–§8.3).
- **Added:** `durability::crc`, a slicing-by-8 CRC-32 shared by the batch
  journal and the segment log; the journal's checksum is unchanged.
- **Added:** `test_support::Fault` variants `SegmentWritePrefix`,
  `SegmentTruncate`, `SegmentSync`, `HintInstall` and `SkipDirSync`, with
  the PAGED-T2 cases that apply at this layer.
- **Known limitations:** no store uses the log until phase 3, so there is no
  on-disk format change for any consumer. The read-time `ReadCrc` fault and
  the full-stack PAGED-T2 cases arrive with phases 2 and 3.

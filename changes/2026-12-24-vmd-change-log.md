---
category: Added
changelog: rusty_vmd has a numbered ChangeLog with cursors and compaction, and Differ appends every change it finds to it.
---
## 2026-12-24 - rusty_vmd: ordered change log, Differ moved onto it (card #1961)

- **Added:** `ChangeLog<T>`, `Seq` and `BadCursor`: entries numbered from 1, replayed with `since(cursor)`, compacted to a retention limit. A cursor behind the compacted range gets `BadCursor::Compacted` (resync from the store, resume at `head()`); one past the head gets `Ahead`. `Differ` appends each poll's changes to `doc_log()` and `report_log()` (default 4096 entries, `Differ::with_retention`); `poll` and `poll_reports` return what they did before. Additive public API only. Design note: remind-me `mem_45611488ebd843dd9745040dd7c6aac1`.
- **Known limitations:** the log is in memory and filled by polling, so writes between two polls are still one entry per path. Not yet done: store-native emission (a `DocStore` port change), persisting the log, rebuilding the reports DB from it, moving the exporter and mount onto it, and driving rusty_fuse TTL invalidation (#1941) from it.

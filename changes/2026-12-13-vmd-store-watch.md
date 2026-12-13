---
category: Added
changelog: rusty_vmd gains a polling change watch (Differ) that works over any DocStore.
---
## 2026-12-13 - rusty_vmd store change watch

- **Added:** `Differ`, `Change` and `ChangeKind` in `rusty_vmd`. `Differ::poll(&store)` reports created, updated and removed documents since the last poll, sorted by path, using only `DocStore::list` and `read`, so the files and SQLite adapters get it with no code. `Differ::primed` skips the existing documents.
- **Known limitations:** polling, not push; each poll reads every head (O(n)). No trait yet: a native change log in an adapter waits for a second call site. Reports (`ReportStore`) are not watched.

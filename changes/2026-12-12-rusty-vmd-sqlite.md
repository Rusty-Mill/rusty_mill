---
category: Added
changelog: Added rusty_vmd_sqlite, a SQLite DocStore adapter for rusty_vmd with durable revisions and history.
---
## 2026-12-12 - rusty_vmd_sqlite: SQLite adapter (Mill Board #1789)

- **Added:** `crates/libs/storage/rusty_vmd_sqlite`. The `DocStore` port over SQLite via the workspace's `rusty_sqlite`; no new third-party dependency. One append-only `doc_rev` table keyed by `(path, rev)`. Revisions are a per-path counter stored with the data, so they are non-reusing and survive restart (the third level in the file-adapter design): a token that is no longer current, such as one from before A -> B -> A, is `Conflict`; a restart on the same file keeps the current token valid. Full history and `read` at a timestamp work. Each write runs in one `IMMEDIATE` transaction (conflict checks, compare-and-set, insert), so two writers on one database file cannot both publish from the same base. The file/directory rule uses indexed ancestor and `path/` range lookups.
- **Added:** database ownership. `open` reads the header first and never writes to a file it does not own: new, zero-length and table-less SQLite files are adopted; anything else needs this crate's `application_id`, `user_version` 1 and the expected columns, or it is refused unchanged, with no WAL sidecar. The journal stays in rollback mode so the main file is always the whole database.
- **Portable copy:** copying the file while no write is in flight is a consistent snapshot; a restored copy is a new lineage, so reopen the store and drop old tokens before writing.
- **Tests:** one conformance suite runs against both `MemStore` and the SQLite adapter, plus foreign v0/v1/WAL/non-SQLite files refused with bytes and directory unchanged, empty files adopted, settled-copy snapshot, restart, rollback, wildcard-prefix and body round-trip cases.
- **Known limitations:** documents only (reports stay behind `ReportStore`); no `watch`; a `Ts` above `i64::MAX` is refused; the whole body is stored as `TEXT` (no deduplication or pruning of old revisions).

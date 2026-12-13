---
category: Added
changelog: Added a SQLite ReportStore for rusty_vmd, so report definitions and snapshots survive a restart.
---
## 2026-12-13 - rusty_vmd_sqlite: ReportStore adapter (Mill Board #1793)

- **Added:** `SqliteReports` in `rusty_vmd_sqlite`, a durable `ReportStore`. Two tables, `report` (path, definition as JSON) and `snapshot` (query key, observed-at, rows as JSON), both `WITHOUT ROWID`. Replacing a report or snapshot is an upsert; `put_report` checks the file/directory rule and writes in one `IMMEDIATE` transaction, the same rule as documents. No new third-party dependency (`rusty_json` is already in the workspace).
- **Separate database:** reports have their own file and `application_id` ("VMDR"), as documents have theirs ("VMDS"). The ownership checks (early header look, exact table text verified in the creating transaction, refuse and leave a foreign file unchanged, rollback journal) are the same code, now parameterised by a `Schema`. A document database is refused as a report database and the reverse. This avoids migrating the document schema that PR 2333 shipped.
- **Changed:** `ReportStore` methods now return `Result` (`report`, `reports`, `snapshot`, `put_snapshot`), so a durable adapter reports I/O and corrupt-row errors instead of hiding them. `MemStore` and `Vmd` are updated; `Vmd::describe` and `refresh` propagate the error. Behaviour with `MemStore` is unchanged.
- **Tests:** one conformance suite runs against `MemStore` and `SqliteReports` (round trip, replace, sorted list, file/directory rule, snapshot replace, missing), plus restart, refused put leaves the store unchanged, `Ts` above `i64::MAX` refused, corrupt rows are errors, foreign and cross-type files refused unchanged, and a full `Vmd` render and etag across a restart.
- **Known limitations:** snapshots are keyed by query key only and never pruned; no `watch` (card #1794); a `Ts` above `i64::MAX` is refused.

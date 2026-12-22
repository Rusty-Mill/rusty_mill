---
category: Changed
changelog: "rusty_mux: the C45 session store now keeps sessions, windows and blocks in SQLite (sessions.db) instead of the multimodal engine's sessions.mmap (card #1912, D1217)."
---
## 2026-12-22 - rusty_mux session store on SQLite

- **Changed:** `rusty_mux_server` saves the model to `sessions.db` through the first-party `rusty_sqlite` (bundled SQLite, the workspace's one rusqlite). A save replaces all rows in one transaction, after the screens as before. Every read is fallible: a file that is not a database, fails `quick_check`, is newer than this build, or holds a bad id, layout or size is moved aside to `<dir>.bad-<secs>` and the server starts empty (D76 unchanged). The server no longer links `rusty_multimodal_db_engine`, `serde` or `uuid`; the directory lock is a plain OS file lock on `server.lock`. Screens and the C70 spool stay plain files.
- **Known limitations:** No release shipped C45, so there is no migration: the first start after this change finds no saved sessions and starts empty, and an existing `sessions.mmap` is left in place, never opened or deleted. Deleting it needs Nano's go.

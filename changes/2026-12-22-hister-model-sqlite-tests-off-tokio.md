---
category: Changed
changelog: rusty-hister-model and rusty_sqlite no longer depend on tokio or sqlx; their tests run on rusty_tokio.
---
## 2026-12-22 - rusty-hister-model and rusty_sqlite tests off tokio

- **Changed:** `rusty-hister-model`'s 131 tests use `#[rusty_tokio::test]`; its dev-dependency on tokio is gone (card #1307, after #413).
- **Changed:** `rusty_sqlite` drops its sqlx and tokio dev-dependencies. The sqlx/rusqlite shared-WAL compat test now lives in `rusty-db` (`tests/sqlite_shared_wal.rs`) and runs through the sqlite driver.
- **Known limitations:** none.

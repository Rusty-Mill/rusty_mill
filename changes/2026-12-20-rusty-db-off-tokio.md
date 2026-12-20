---
category: Changed
changelog: rusty_db callers and tests no longer need a tokio runtime; sqlx runs on a private runtime inside the drivers.
---
## 2026-12-20 - rusty_db runs without a caller tokio runtime (#909, card #413)

- **Changed:** new `rusty-db-bridge` crate runs each sqlx driver (SQLite, Postgres, MySQL) on a private tokio runtime and returns results over `rusty_tokio` channels, per ADR-0015. `rusty_db_core::with_timeout` now uses `rusty_tokio::time`, `rusty-db-core` no longer depends on tokio, and the `rusty-db` tests use `#[rusty_tokio::test]`. Public `rusty_db` API is unchanged.
- **Known limitations:** each query hops threads and clones its SQL and parameters. A call cancelled mid-flight (e.g. by `with_timeout`) closes its physical connection rather than returning it to the pool (it may be mid-query or inside a raw-SQL transaction), so that `Connection` fails afterwards; SQLite and Postgres connections now implement `close`. Bridge cost is not yet measured (ADR-0015 asks for it). Postgres and MySQL tests are compiled but need live servers to run.

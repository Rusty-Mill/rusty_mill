---
category: Changed
changelog: "rp-router: the Postgres backend runs tokio-postgres on a private one-thread runtime it owns, so callers and persistence tests need no tokio runtime (card #1305, ADR-0015)."
---
## 2026-12-22 - rp-router: contain tokio-postgres

- **Changed:** `PostgresBackend` connects and runs the tokio-postgres connection task on a private one-thread tokio runtime owned by the backend, shut down on drop with `shutdown_background`. Queries are unchanged. rp-router's persistence tests run on `rusty_tokio::test`; the nine Postgres tests pass against a live Postgres 16 with no tokio runtime present.
- **Added:** `PersistenceError::Runtime` and `PersistenceError::Join` (runtime start and connect-task failures). No code outside the module matches on the enum.
- **Why:** card #1305; ADR-0015 offers the private-runtime fallback when moving persistence onto rusty_db is heavy. Moving would also add a second runtime bridge and a rewrite of the Postgres paths.
- **Known limitations:** tokio stays a normal dependency of rp-router (contained). wiremock-based tests stay on tokio until #1372. rp-server still carries the TokioBridge until #1326.

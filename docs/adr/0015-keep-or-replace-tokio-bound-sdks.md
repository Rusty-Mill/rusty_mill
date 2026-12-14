# ADR-0015: Keep or replace the tokio-bound SDKs (sqlx, tokio-postgres, meilisearch-sdk, aisdk)

Status: Accepted (owner, 2026-12-14; Mill Board #1237, GitHub #706)
Date: 2026-12-13

## Context

ADR-0002 classes "SQLx-based database adapters" as Tier A but says nothing about the other SDKs that keep crates on `tokio` in the #686 migration (`docs/research/ASYNC-RUNTIME-INVENTORY.md`, gap G9). Their approval gates every M4 card (#414). Issue #706 asks for a keep-or-replace record with reasons and a revisit condition.

Checked against `main` on 2026-12-13. Counts are call-site lines in `src/`, not a vetted audit.

| SDK | Workspace users | Footprint | Why it needs tokio |
| --- | --- | --- | --- |
| `sqlx` 0.9 (`runtime-tokio`) | `rusty-db-{sqlite,postgres,mysql}`; dev-only oracle in `rusty_sqlite`; reached by `rusty-hister-model` through `rusty-db` | 14 / 24 / 29 `sqlx::` lines in 703 / 817 / 656-line drivers | `rt::{spawn,timeout,sleep}` panic without a tokio `Handle`. All 391 `rusty-db` tests and `rusty_db_core::with_timeout` stay on tokio (#909). |
| `tokio-postgres` + `-rustls` | `rp-router` (`persistence.rs`, 10 lines) | one module | The connection task runs on the caller's tokio runtime. |
| `meilisearch-sdk` 0.33 | `rusty-search-meilisearch` (optional feature of `rusty-search`) | ~1.1k lines, 6 SDK lines | reqwest underneath. |
| `aisdk` 0.5.2 | `rk-agui`, `rk-kernel`, `rk-feed`, `rk-app`, rusty_key desktop shell | 52 `aisdk::` lines | reqwest and `tokio::spawn`. |
| `redis`, `aws-sdk-s3` | none in the workspace now | n/a | The inventory lists them (`rusty-ibm-acp`, `remind_me_core`); neither is in any manifest on `main`. |

## Options, per SDK

- **(a) Replace in-house** on `rusty_request` / `rusty_tokio` or a first-party driver.
- **(b) Keep, runtime contained in the adapter.** The adapter owns a private tokio runtime on its own thread and exposes only `rusty_tokio`-friendly futures. Callers and their tests run on `rusty_tokio` alone. The tokio dependency stays, but it is private to one crate.
- **(c) Keep on the caller's tokio.** Status quo. Every caller and test stays tokio. This is what blocks M4.

## Recommendation

| SDK | Verdict | Reason | Revisit when |
| --- | --- | --- | --- |
| sqlx | **Keep, (b)** | Postgres and MySQL wire protocols plus TLS plus pooling is a large, security-sensitive rewrite for little gain. ADR-0002 already allows it. Containing it lets `rusty-db` tests, `with_timeout` and `rusty-hister-model` tests leave tokio. | A first-party Postgres or MySQL client passes the `rusty-db` conformance tests. SQLite may move earlier to `rusty_sqlite` (options report: #1387). |
| tokio-postgres | **Replace by consolidation** | Move `rp-router` persistence onto the `rusty-db` Postgres driver, so one SDK (sqlx) remains. If that proves heavy, fall back to (b). | Never needs its own revisit; it ends with the move. |
| meilisearch-sdk | **Replace, (a)** | It is a REST API and the other search backends already use `rusty_request`. Small, optional, no security-critical logic. | n/a |
| aisdk | **Replace, (a)** | Provider chat clients already exist in `rp-core` and `adk-models`. 52 call sites in one app, and it holds reqwest and tokio inside `rusty_key`. | n/a |
| redis, aws-sdk-s3 | **Not present** | If reintroduced, default to (b) and amend this ADR. | n/a |

Tier changes: sqlx adapters stay Tier A; the other three move to Tier T with the replacement as their tracked milestone. This sets the M4 scope: #1305, #413, #1309, #1312, #1316.

## Owner decision

Nano approved the recommendation above as written on 2026-12-14, by choosing "Approve as recommended" on the decision card in the Rusty Tokio project thread (card message `cmsg_01L66uenuMCZYcNXkJpbB63zE4doNvom9EFbkpN1vkgU1t`). The decision is not yet in the remind-me log: the write was refused because no project is registered for this work (see Mill Board #1237, `UNLOGGED:` comment). Cite its D-number here once logged.

## Consequences

- (b) for sqlx means one adapter crate with a runtime thread and a bridge. This costs a thread and a channel hop per query batch; measure before shipping.
- Tests for `rusty-db` can drop `#[tokio::test]` only after the bridge lands.
- Replacing `aisdk` and `meilisearch-sdk` is a public behaviour risk for `rusty_key` and `rusty-search` users; each ships as its own PR.

---
category: Changed
changelog: cargo-deny now bans direct axum, hyper and tower dependencies, with named exceptions for the third-party crates that still use them.
---
## 2026-12-07 - Keep axum, hyper and tower out of the workspace

- **Changed:** `deny.toml` bans `axum`, `hyper` and `tower` as direct dependencies of any workspace crate (#1389). Only the listed third-party wrappers may still pull them in, plus `rusty_tonic` for `tower`. `rusty_tonic` uses `tower` only as a dev-only tonic oracle today, but the exception is package-wide: cargo-deny does not check that it stays dev-only. ADR-0002 records the status.

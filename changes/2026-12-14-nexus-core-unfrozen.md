---
category: Changed
changelog: Restore 36 Nexus Rust core crates to the workspace; five crates that need the old rusty-mcp API stay frozen.
---
## 2026-12-14 - Nexus Rust core back in the workspace

- **Changed:** 36 of the 41 Nexus crates are workspace members again (card #1800). They build, test and pass clippy. `nexus-formats` follows the `zip` 9 API, `tracing` use goes through `rusty_log`, `r2d2_sqlite` is pinned to 0.36 to match `rusqlite` 0.41, `wasmtime` moves 44 to 51 and `git2` 0.20 to 0.21 (cargo-deny advisories), `deny.toml` allows MIT-0 and Unicode-DFS-2016, and their `tokio`, `reqwest` and `futures` use is on the tokio-family allowlist.
- **Known limitations:** `nexus-mcp`, `nexus-remote`, `nexus-cli`, `nexus-tui` and `nexus-bootstrap` stay frozen until `nexus-mcp` is ported to `rusty_mcp_server`. The TypeScript front end stays out of the workspace.

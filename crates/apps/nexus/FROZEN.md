# Nexus: Rust core restored, five crates still frozen

Frozen 2026-10-07; core restored 2026-12-14 (card #1800). Nexus is a source
for the Wheelhouse markdown editor (#1799), not a target for new integrations.

## What is in the workspace

36 of the 41 crates are workspace `members` again and build, test and pass
clippy with the rest. Three changes made that possible:

- `nexus-formats` follows the `zip` 9 API (`name()` returns a `Result`).
- Direct `tracing` use moved to `rusty_log`, as the tracing-facade rule requires.
- `r2d2_sqlite` is 0.36 to match `rusqlite` 0.41 (D1113, mem_1ca285275d2c481988f75c190b9b0bb0).
- `wasmtime` 51 and `git2` 0.21 clear the cargo-deny advisories (small port in `nexus-git`).
- Their `tokio`/`reqwest`/`futures` use is on `TOKIO_FAMILY_ALLOWLIST`
  (D1114, mem_805a0419f878453aa0299928cba460e1); moving them to `rusty_tokio` is later work with no removal card yet.

## Still frozen (in `exclude`)

`nexus-mcp`, `nexus-remote`, `nexus-cli`, `nexus-tui`, `nexus-bootstrap`.
`nexus-mcp` depends on a workspace `rusty-mcp` crate that no longer exists
(it was split into `rusty_mcp_proto`, `rusty_mcp_server`, `rusty-mcp-client`)
and on `rmcp` macros; the other four depend on it through `nexus-bootstrap`.
Unfreezing them means porting `nexus-mcp`'s server (about 8,000 lines) to
`rusty_mcp_server`.

The TypeScript front end (`shell/`, `packages/`) stays out of the Cargo workspace.

## Retire

Deleting the tree is a separate, explicitly approved change. See
`docs/research/CONSOLIDATION-AUDIT.md` §3.

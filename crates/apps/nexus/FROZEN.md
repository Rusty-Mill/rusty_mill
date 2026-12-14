# Nexus: Rust core restored, five crates still frozen

Frozen 2026-10-07; core restored 2026-12-14 (card #1800). Nexus is a source
for the Wheelhouse markdown editor (#1799), not a target for new integrations.

## What is in the workspace

36 of the 41 crates are workspace `members` again and build, test and pass
clippy with the rest. Three changes made that possible:

- `nexus-formats` follows the `zip` 9 API (`name()` returns a `Result`).
- Direct `tracing` use moved to `rusty_log`, as the tracing-facade rule requires.
- `wasmtime` 51 and `git2` 0.21 clear the cargo-deny advisories (small port in `nexus-git`).
- Their `tokio`/`reqwest`/`futures` use is on `TOKIO_FAMILY_ALLOWLIST`
  (owner decision, 2026-12-14); moving them to `rusty_tokio` is later work.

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

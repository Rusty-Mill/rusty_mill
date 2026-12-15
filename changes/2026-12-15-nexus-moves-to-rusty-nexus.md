---
category: Removed
changelog: Moved Nexus to its own repository, Rusty-Mill/rusty_nexus.
---
## 2026-12-15 - Nexus moves to Rusty-Mill/rusty_nexus

- **Removed:** `crates/apps/nexus` (41 crates, the `shell/` Tauri app and the pnpm tree). History for the path is preserved in `Rusty-Mill/rusty_nexus` (PR #1 there); history from before the ADR-0003 layout move stays only in this repo.
- **Changed:** root `Cargo.toml` drops the nexus `exclude` entries, the `nexus-plugin-api`/`nexus-hashline` workspace dependencies and their `cargo-shear` ignores. Nothing outside Nexus depended on it.
- **Supersedes:** PR #2384 (restore Nexus core to the workspace), whose changes are carried in the rusty_nexus move.
- **Follow-up:** the workspace dependencies hoisted only for Nexus (for example `wasmtime`, `git2`, `tree-sitter-*`) are now candidates for removal; they stay listed in the `cargo-shear` ignore list until then.

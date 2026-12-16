---
category: Removed
changelog: Removed the retired rusty_tick task manager from the workspace.
---
## 2026-12-15 - rusty_tick removed

- **Removed:** `crates/apps/rusty_tick` (Rust server and Vite/React web UI), its workspace member and `Cargo.lock` entry, and its row in `docs/WORKSPACE-MAP.md`. rusty_tick was retired on 2026-11-26; its CI jobs went in the previous PR. No other crate depends on it. Historical docs, ADRs and release notes that mention it are left as written.
- **Known limitations:** `rusty_tick` was the only code outside the engine that used `FullTextIndex`; the engine's own tests and benches still cover it.
- **Fixed:** the Mux `web_view` convergence test compared the owner's and the page's screens at the command's output, before the shell's next prompt had reached both, so it failed intermittently in the merge queue. Both sides now wait for the prompt row first. Test-only.
- **Fixed:** `rusty_mill_board/tests/wheelhouse_write_drift.rs` read the Wheelhouse write-call fixture from the path it had before card #1832 moved it to `rusty_board_ui`, so the test target did not compile on main and workspace clippy and tests failed on every PR. It now reads the fixture from its new path. Test-only.

---
category: Changed
changelog: "rusty_key: rk-compose, rk-feed and rk-agui, and the rk-app tests that do not touch its runtime, run on rusty_tokio; the tokio ratchet entries for the three are gone (card #1314)."
---
## 2026-12-22 - rusty_key crates on rusty_tokio

- **Changed:** `rk-compose` (process and timeout), `rk-feed` (fs, process, timers, channels, `JoinSet`) and `rk-agui` (spawn, `select!`, runtime handle) use `rusty_tokio`; their tests are `#[rusty_tokio::test]`, as are the `rk-app` tests that do not need its tokio runtime. The three crates no longer list `tokio`, and their `TOKIO_FAMILY_ALLOWLIST` entries are deleted.
- **Changed (public API):** `KeyAgent::new` takes a `rusty_tokio::runtime::Handle`; `ToolExecutor::build` returns a `rusty_tokio::process::Command`; `BashStream::set`, `Session::set_bash_sink` and the desktop shell's bash channel use `rusty_tokio`'s unbounded sender.
- **Why:** card #1314, after #1312 removed aisdk.
- **Known limitations:** `rk-app` still depends on `tokio` (its runtime, `acp`, `mcp_server`, gateway bridge and their tests) until card #1328, so `rk-agui` still reaches tokio through it. The desktop shell was edited but not built here (no GTK in the container).

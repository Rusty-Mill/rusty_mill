---
category: Changed
changelog: rk-feed no longer depends on aisdk or reqwest; web_fetch uses rusty_request.
---
## 2026-12-20 - rk-feed off aisdk and reqwest

- **Changed:** rk-feed advertises tool schemas from its own `ToolSpec` instead of aisdk's `#[tool]` descriptor, and `web_fetch` reads over `rusty_request`. The advertised name and JSON schema of every built-in and web tool are byte-identical, pinned by `tests/schema_snapshot.rs`. The 30 s fetch deadline still covers headers and body, redirects are still capped at 10, and the 2 MB receive budget is unchanged.
- **Changed:** public `rk_feed::AiSdkTool` is now `rk_feed::FnTool`, built from a new `rk_feed::ToolSpec`. No other crate used it.
- **Known limitations:** `web_fetch` starts the idempotent rusty_tokio fallback runtime itself, so callers on a plain tokio runtime (the CLI without `mcp-server`, the desktop shell) keep working; a test pins it. rusty_request drains redirect-response bodies before following, so a hostile redirect body costs bandwidth up to the 30 s deadline, not memory; the 2 MB budget applies to the final response only. rk-feed still uses tokio for fs, process and sync (card #1314). Card #1897, parent #1312.

---
category: Changed
changelog: The workspace `thiserror` entry is now 2, and `rusty-mcp-client` uses it instead of its own direct `thiserror = "2"`.
---
## 2026-12-07 - Workspace thiserror entry moves to 2; rusty-mcp-client uses it

- **Changed:** the root `[workspace.dependencies]` `thiserror` goes from `"1"` to `"2"`, and `rusty-mcp-client` now declares `thiserror = { workspace = true }`. Its direct pin existed because the workspace entry was still on 1; switching without the bump would have downgraded it. The six other crates on the workspace entry (`rusty_a2a`, `rusty_fair_play`, `rusty_fair_play_domain`, `rusty_fedora_agent`, `sessionmgr-daemon`, `sessionmgr-tui`) now resolve thiserror 2 and compile unchanged (Mill Board #139).
- **Known limitations:** about 60 manifests still pin `thiserror = "2.0"` directly; moving them is out of scope here.

---
category: Added
changelog: rusty_orch workspace refresh warms a project's shared build cache (base/target) from a reviewed commit (#1380).
---
## 2026-12-14 - workspace refresh warms the shared build cache

- **Added:** `rusty_orch workspace refresh --workspace <root>/<project> --repo <repo> --commit <sha> -- <build command>...` fetches the commit into the workspace's base mirror, runs the build command in a read-only view of it with `CARGO_TARGET_DIR` set to a fresh directory, and swaps the result in as `base/target` only when the build succeeds (a failed build keeps the old cache). Before this, nothing outside tests ever built `base/target`, so every layered-workspace session started with a cold cache. Builders still copy it with reflinks (D256); nothing in admission changed.
- **Known limitations:** the build runs unjailed with orch's privileges and runs the repo's build scripts, so run it on a reviewed commit of the main branch only. It is a manual or timer-driven command; nothing calls it after merges yet. The base must be bound to the same `--repo` as the sessions (refused otherwise). Linux only.

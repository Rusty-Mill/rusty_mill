---
category: Added
changelog: The layered workspace builds a shared read-only view per commit and a critic's jail roots (#1380 S3).
---
## 2026-12-10 - Critic view and jail roots (#1380 S3)

- **Added:** `builder::workspace::ensure_view` makes `views/<commit>` once from the base, with no write bit on any file or directory, and reuses it; `Workspace::critic_roots` names a critic's read roots (view, toolchain) and its scratch write root and cwd. No critic is launched (D104 item 8).
- **Known limitations:** read-only here means mode bits plus the jail's Landlock roots; agents share orch's uid in v0 (D161), so Landlock is the boundary. Nothing calls `ensure_view` yet.

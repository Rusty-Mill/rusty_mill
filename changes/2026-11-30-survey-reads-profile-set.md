---
category: Changed
changelog: "rusty_orch: Survey's base call reads the pinned baseline from `bbp profile-set`; `lens run --baseline` is removed (#1456 slice 5d)."
---
## 2026-11-30 - Survey reads the pinned baseline from BBP

- **Changed:** `rusty_orch lens run` reads the task's frozen profile set with `bbp profile-set` (D~lel:1456:profile-set-read) and gives Survey's base call a worktree of its `baseline`. The unverified `--baseline` stopgap is removed (Q~lel:1456:baseline-source, answered).
- **Added:** `orch_lens::frozen` (strict parse of the command's output; `Frozen::protects` uses `rusty_bbp::paths`).

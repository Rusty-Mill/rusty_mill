---
category: Changed
changelog: "rusty_orch: Survey's base call reads the pinned baseline from `bbp profile-set`; `lens run --baseline` is removed (#1456 slice 5d)."
---
## 2026-11-30 - Survey reads the pinned baseline from BBP

- **Changed:** `rusty_orch lens run` reads the task's frozen profile set with `bbp profile-set` (D339) and gives Survey's base call a worktree of its `baseline`. The unverified `--baseline` stopgap is removed (Q87, answered by D339).
- **Added:** `orch_lens::frozen` (strict parse of the command's output, rechecking the host's baseline and glob rules, which the digest does not cover; `Frozen::protects` uses `rusty_bbp::paths`). The host's `check_glob` and `is_commit_id` move to `rusty_bbp::paths` (re-exported from `profiles`, no behaviour change).

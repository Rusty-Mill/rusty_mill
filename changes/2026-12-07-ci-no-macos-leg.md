---
category: Fixed
changelog: CI no longer asks for a macOS runner, so a queue entry that touches rusty_rand cannot wait forever for one.
---
## 2026-12-07 - CI drops the rusty_rand macOS leg

- **Fixed:** the merge queue's `rusty_rand per-OS backends` job ran a `macos-latest` leg whenever rusty_rand was affected. The project does not run CI on macOS, so that leg sat queued with no runner and held every queue entry behind it (#2192 waited over an hour). `ci_plan.py` no longer emits a macOS platform, and the job keeps only its Linux cross-checks (aarch64 and riscv64), skipped like the other Linux jobs when a green PR run already tested the tree.
- **Known limitations:** rusty_rand's other-Unix `/dev/urandom` path is no longer built in CI. A test now fails if the workflow or planner asks for a macOS runner again.

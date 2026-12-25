---
category: Changed
changelog: rb_rlbot_launch README states the Linux-only contract and the group-id reuse limit (card #1353).
---
## 2026-12-25 - rb_rlbot_launch: state the Linux contract

- **Changed:** README documents that teardown is verified on Linux only, that a process-group id could be reused after a group has fully exited (narrow race, not closed), and the Windows `cmd /S /C` form.

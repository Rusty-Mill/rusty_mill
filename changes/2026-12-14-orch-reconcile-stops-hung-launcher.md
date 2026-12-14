---
category: Added
changelog: rusty_orch builder reconcile now stops the recorded launcher of a session it aborts.
---
## 2026-12-14 - Reconcile stops a hung builder launcher (card #1635)

- **Added:** each builder launch records its launcher's pid, start time and boot id in a new `builder_pids` sidecar table (own v1 tag; `builder_launch` unchanged). After `builder reconcile` aborts a row it sends SIGTERM to that launcher, through a pidfd opened before the identity check, only when pid, start time and boot id all match, never to itself or a reused pid (D1105).
- **Known limitations:** Linux only. A launch from before this change has no record and is not signalled; the fence still stops it at its next save. Adopting a live block and resume are not built.

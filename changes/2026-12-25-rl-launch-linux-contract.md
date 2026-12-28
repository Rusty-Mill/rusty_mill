---
category: Changed
changelog: rb_rlbot_launch README states the best-effort Linux contract and its limits: PGID reuse, incomplete /proc scans, unverified Windows (card #1353, D1268).
---
## 2026-12-25 - rb_rlbot_launch: state the Linux contract

- **Changed:** README documents that teardown is best effort on Linux: numeric PGID reuse can happen before the liveness check, the `/proc` scan skips unreadable entries, and Windows is unverified. Cites D1268.

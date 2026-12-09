---
category: Added
changelog: Document a systemd timer that runs rusty_orch builder reconcile on a schedule (#1635).
---
## 2026-12-09 - Schedule for `builder reconcile`

- **Added:** `docs/projects/let-em-loose/1635-reconcile-timer.md`, a systemd service and timer (cron alternative) that run the one-shot `rusty_orch builder reconcile` every 5 minutes. Docs only; orch gains no loop or scheduler.

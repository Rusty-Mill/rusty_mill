---
category: Added
changelog: Plan for moving rusty_orch's orch-store onto segment stores (card #1354): slices, migrate and rollback commands, operator steps; no code yet.
---
## 2026-11-30 - orch-store segments migration plan (#1354)

- **Added:** `docs/projects/let-em-loose/1354-orch-store-segments-plan.md`: three slices (retire the legacy assignments read-through, migrate/rollback commands, switch to segments), the migrate command's lock and verify steps, both rollback windows, and the operator steps for `/srv/lel/orch-state` on BaileyAi. Decision D~lel:1354:orch-store-segments-plan-defaults and open question Q77.
- **Known limitations:** plan only. Code waits on paged phase 3 (#1647-#1649), phase M (#1112) and Nano's approval; no migration runs on real data.

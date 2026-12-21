---
category: Added
changelog: `rusty_orch lens run --builder-flags <file>` builds each candidate claim before review and reviews a claim whose builder gave up on paper.
---
## 2026-12-19 - Builder loop inside lens run (#1848)

- **Added:** with `--builder-flags` (a file of `builder run` flags: `--repo`, `--base`, `--cgroup-parent`, `--slots`, `--mux-ctl`, token and gateway flags), `lens run` starts a builder session, one after another, on each open candidate claim when the lenses go quiet, then looks again. A claim whose sessions ended twice with no candidate, or whose budget is spent, sets `Card::exhausted` from the stored session rows and is reviewed on paper. No scheduler-state change; no flag, no change.
- **Changed:** `lens run` lets go of its store lock around a builder session (the session opens the store itself).
- **Known limitations:** sessions run in turn, not up to `max_live`; a session left live by a crash blocks its claim until `builder reconcile`; the live path needs a real run to verify.

---
category: Added
changelog: rusty_orch gains the layered-workspace layout and a lock-guarded base mirror (#1380 S1).
---
## 2026-12-10 - Layered workspace layout and base (#1380 S1)

- **Added:** `orch_bbp::workspace`, the typed `/srv/lel/<project>/` layout (D255, D257), and `builder::workspace`, which creates the bare base mirror of `--repo` and fetches a missing commit under the workspace lock, with `gc.pruneExpire=never`.
- **Known limitations:** nothing calls it yet: no flag, no verb. The builder clone, critic view, build cache and GC are S2 to S5.

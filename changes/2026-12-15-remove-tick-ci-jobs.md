---
category: Removed
changelog: CI no longer builds or tests the retired rusty_tick web UI.
---
## 2026-12-15 - rusty_tick CI jobs removed

- **Removed:** the `rusty-tick-web` and `rusty-tick-e2e` jobs, their `required-gate` entries, the `tick` planner output and its tests. rusty_tick was retired on 2026-11-26.
- **Known limitations:** the `rusty_tick` crate itself is still in the workspace; a follow-up PR removes it.

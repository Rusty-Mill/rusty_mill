---
category: Changed
changelog: Settings shows Opacity as a slider with the typed value beside it (Mill Board #1540).
---
## 2026-12-10 - Settings: Opacity as a slider (Mill Board #1540)

- **Changed:** the `Opacity` row draws a slider with its percentage beside it (gui-design D125). Clicking the rail sets the value, snapped to the 5% grid and never below 30%; arrows, Home/End and typing a number still work. On the CPU renderer the row stays visible and disabled with its reason.
- **Known limitations:** the slider takes clicks only; dragging it is not built.

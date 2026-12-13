---
category: Changed
changelog: rusty_term hosted tabs now get Left, Right, R (refresh) and P (cycle) keys, for the Wheelhouse Mill Board tab.
---
## 2026-12-13 - rusty_term gui: more keys for hosted tabs (#1706)

- **Changed:** `TabKey` gains `Left`, `Right`, `Refresh` (R) and `Cycle` (P), mapped from the arrow keys and plain R and P while a hosted tab is open. Let Em Loose and Portfolio ignore them. Esc still does nothing (D105).
- **Known limitations:** Nothing uses them until the Mill Board tab lands.

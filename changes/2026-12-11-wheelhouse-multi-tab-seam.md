---
category: Changed
changelog: rusty_term's gui host can now show several app tabs and passes them more keys; Wheelhouse still shows only the Let Em Loose tab.
---
## 2026-12-11 - rusty_term gui: several hosted tabs (#1706 seam)

- **Changed:** `run_attached` takes a factory returning a list of `ExternalTab`s. The strip draws each, one page shows at a time, and a tab's worker posts go to that tab. `TabKey` gains `Left`, `Right`, `Enter`, `Refresh` (R) and `Cycle` (P). Esc still does nothing (D105). Behaviour with one tab is unchanged.
- **Known limitations:** The strip has one inbox chip, for the first tab that has a badge. Wheelhouse still hosts only Let Em Loose until the Mill Board tab lands.

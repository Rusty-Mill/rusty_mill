---
category: Added
changelog: "Wheelhouse: `panel_opacity` in `[wheelhouse]` (or a tab's own section) asks for a see-through content panel; `wheelhouse::glass::panel_opacity` reads it (card #1846)."
---
## 2026-12-25 - Wheelhouse: panel opacity setting

- **Added:** `wheelhouse::glass::panel_opacity(get, tab) -> Result<f32, String>`. It reads `panel_opacity` (a quoted number, 0 to 1) from the tab's own section (`[board]`, `[portfolio]`, `[lel]`), else from `[wheelhouse]`, else returns 1.0 (opaque, the D1132 default). A value outside 0 to 1, or not a number, is an error that names its section.
- **Changed:** the `glass` module is public so the setting's reader can be used by the binary and the tab hosts.
- **Why:** card #1846 slice 2 (D1142, D1232). The value is only a request: `Chrome::panel` (slice 1, PR 2643) clamps it to the tested floor.
- **Known limitations:** no painter reads it yet, so setting it changes nothing on screen. The Board, Portfolio and LEL painters follow as their own slices, then the quality-step order.

---
category: Added
changelog: "Wheelhouse: `panel_opacity` below 1.0 makes the Portfolio tab's content panel see-through glass, clamped to a tested floor (card #1846)."
---
## 2026-12-25 - Portfolio: opt-in glass content panel

- **Added:** `panel_opacity = "0.9"` under `[wheelhouse]` or `[portfolio]` now acts on the Portfolio tab. Below 1.0 the whole panel is glass over the accent wash instead of the opaque base fill. `Chrome::panel` clamps the value to the tested floor (0.75 with the GPU's blur, 0.9 on the CPU path); reduced transparency, increased contrast or `WHEELHOUSE_GLASS=0` keep it opaque. A failed GPU frame is redrawn at the CPU floor in that frame. A bad value is printed once and the panel stays opaque.
- **Added:** `Chrome::admit(panel, glass)` in `rusty_render`, the one place a panel material is checked against the glass flags; the Portfolio painter uses it. On an opted-in panel every row is primary text, because `muted`, `dim` and the accent do not hold 4.5:1 over the worst backdrop.
- **Why:** card #1846, the second painter after the Mill Board tab. LEL and the quality-step order follow.
- **Known limitations:** not yet seen on a GPU (Beast capture needed). Default is unchanged: opaque. Depends on PR 2652's `paint_for`.

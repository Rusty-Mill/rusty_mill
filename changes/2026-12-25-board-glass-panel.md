---
category: Added
changelog: "Wheelhouse: `panel_opacity` below 1.0 makes the Mill Board tab's content panel see-through glass, clamped to a tested floor (card #1846)."
---
## 2026-12-25 - Board: opt-in glass content panel

- **Added:** `panel_opacity = "0.9"` under `[wheelhouse]` or `[board]` now acts on the Mill Board tab. Below 1.0 the whole tab panel is glass over an accent wash instead of the opaque base fill. `Chrome::panel` clamps the value to the tested floor (0.75 with the GPU's blur, 0.9 on the CPU path), and reduced transparency, increased contrast or `WHEELHOUSE_GLASS=0` keep the tab opaque. A bad value is printed once and the panel stays opaque.
- **Added:** `rusty_board_ui::paint::view_panel` and `scene_panel`, which take the panel material; `view_with` and `scene_with` are unchanged and draw the opaque tab. On an opted-in panel every `muted` text and the accent-coloured panel headings draw in the primary colour, because neither holds 4.5:1 over the worst backdrop.
- **Why:** card #1846 slice 3 (D1142, D1232), the first painter. Portfolio and LEL follow, then the quality-step order.
- **Known limitations:** not yet seen on a GPU (Beast capture needed); on the CPU path there is no blur, so the floor is 0.9. Default is unchanged: opaque.

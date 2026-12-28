---
category: Fixed
changelog: "Wheelhouse: a failed GPU frame of the glass Board panel is redrawn at the CPU's opacity floor, and the glass flags win over any panel material (card #1846)."
---
## 2026-12-25 - Board panel: GPU fallback floor and flags

- **Fixed:** with `panel_opacity` below 1.0, a GPU that failed kept the GPU's opacity floor (0.75) on its first fallback frame; the CPU's floor is 0.9. `glass::Raster::paint_for` now asks for the scene per backend and redraws a failed GPU frame with the CPU's panel in that same frame. The floors stay in `Chrome::panel` only.
- **Fixed:** `rusty_board_ui::paint::view_panel` and `scene_panel` apply the glass flags to any material they are given, so reduced transparency and increased contrast leave the plain opaque tab even for a translucent material from an earlier call.
- **Why:** review findings on PR 2650, which was queued when they arrived. Card #1846; the default (opaque) is unaffected.
- **Tests:** a fake GPU that always fails (first and later frames against an independently built CPU scene at 0.75, 0.8 and 0.9, and an opaque-flag case), and the flags against a 0.5 material for each accessibility flag and for no glass flags.

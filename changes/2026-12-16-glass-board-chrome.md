---
category: Added
changelog: The Mill Board tab can draw its header and column strip as glass, opaque under reduced transparency or increased contrast (glass L5, card #1845).
---
## 2026-12-16 - Glass on the Mill Board tab chrome

- **Added:** `Node::glass` and `Chrome::glass(flags)` in `rusty_render`: chrome glass is the `raised` token as tint and `line` as rim, no new colour (D1132), opaque under reduced transparency or increased contrast. In `rusty_board_ui`, `view_with`, `scene_with` and `paint_with` take `Option<Flags>`; with `Some`, the header and the column strip are glass and text on them is the primary text colour. `view`, `scene` and `paint` are unchanged and opaque, so existing tab tests and goldens pass unchanged.
- **Tests:** only the chrome bars are glass; opaque flags give opacity 1.0; the CPU draws the translucent fill and leaves the card rows alone; text holds the 4.5:1 floor over black and white backdrops in dark and light.
- **Known limitations:** The host (Wheelhouse) still calls the opaque `paint`; passing `Some(flags)` is a one-line change for the host, not made here. The tab has no sheet, popover or toast nodes yet, so only the header and the column strip exist as chrome. `muted` and `accent` text do not hold 4.5:1 over the worst backdrop in dark, so glass bars use primary text. wgpu draws the same scene with the L2 pass; not run on a real GPU here.

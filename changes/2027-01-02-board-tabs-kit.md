---
category: Changed
changelog: The Mill Board tab's column strip is drawn by the rusty_ui kit tabs (card #1865).
---

## 2027-01-02 - Board column strip on the kit tabs (card #1865)

Refs card #1865. Nano chose this (D1307) to give the kit a second real call
site and a shipped wasm module that uses it. `rusty_board_ui`'s hand-drawn
column strip is now `rusty_ui::tabs`: ids are unchanged (`Target::Column(i)`),
labels are still cut to their share of the strip (equal cells return when tabs
would not fit the canvas), the picked column is raised
with an accent underline. Look changes: tabs are as wide as their label, not
equal cells; on glass, unpicked columns are muted. The pinned fingerprints
(painted, narrow, washed glass) are re-pinned after viewing the render.

Wasm size, `rusty_board_web`, `--release` for `wasm32-unknown-unknown`, raw:
390126 B on main, 395411 B here, +5285 B (no wasm-opt, no gzip).

---
category: Added
changelog: Pixel controls for the settings page (segmented, select, switch, slider, list row, notice), not yet shown.
---
## 2026-12-09 - C61 T5b slice A: pixel settings widgets

- **Added:** `gui/widgets.rs` (card #1540): the controls the theme and font frames draw (gui-design D121-D125), each painting into a pixmap and returning its hit boxes, with focus ring and the 45% disabled look.
- **Known limitations:** nothing uses them yet; slice B puts the settings page on them.

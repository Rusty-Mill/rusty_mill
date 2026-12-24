---
category: Added
changelog: Wheelhouse's Portfolio tab title bar draws as chrome glass, on the CPU and GPU, opaque under reduced transparency or high contrast.
---
## 2026-12-24 - Glass chrome on the Portfolio tab

- **Added:** the Portfolio tab's title bar is chrome glass over the soft accent wash, as the board's bars are (D1132, card #1947). Rows and detail stay opaque. Reduced transparency or increased contrast make the bar opaque with no wash; `WHEELHOUSE_GLASS=0` turns it off.
- **Changed:** the board's raster is now the shared `glass::Raster` (scene in, pixmap out, GPU with CPU fallback), and the wash and glass-bar helpers moved from `rusty_board_ui` to `rusty_render::Chrome` so tabs share them. No change to the board's pixels.
- **Known limitations:** no Beast (GPU) capture yet; the card's capture step needs that machine.

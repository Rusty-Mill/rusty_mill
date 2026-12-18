---
category: Changed
changelog: A test renders the glass Mill Board tab through the real raster and checks glass sits only on the chrome bars (card #1885).
---
## 2026-12-18 - End-to-end test of the glass board

- **Tests:** `the_glass_board_differs_from_the_plain_one_only_in_the_chrome_bars` in Wheelhouse's board raster draws the board with glass on and off through the real raster (the GPU where an adapter is found, otherwise the CPU's translucent fill) and pins the two bars as fixed regions (header and column strip, inside the 16 px panel margin; not read from the scene, so a content row that gained glass cannot widen them), and checks that outside them every channel (opacity and see-through included) matches the plain board to within a level of rounding over a non-empty, mostly painted content region, and that the header and the column strip each changed. No new dependency. It runs on software Vulkan in CI's `gpu` feature runs and falls back to the CPU where there is no adapter.
- **Not changed:** no runtime or material behaviour. The glass pass itself keeps its own goldens in `rusty_render_wgpu`.
- **Known limits:** compares the glass board with the plain one, not against a stored image, since GPU output differs between drivers.

---
category: Added
changelog: rusty_ui::Icon, the stroke icon set as vector strokes, drawn in the host gallery (card #1891).
---
## 2026-12-22 - rusty_ui icon set (card #1891)

- **Added:** `rusty_ui::Icon` (21 pack icons) with `Icon::stroke(x, y, size, width, color) -> Item::Stroke`, built on `rusty_render`'s vector items. The existing `rusty_render::paint::icons` path constants stay the single source; no duplicated geometry. The host gallery draws the whole set along its bottom edge.
- **Known limitations:** tests prove each stroke item is pixel-identical to `Pixmap::icon` and stays in its box (native and WASI). A GPU-against-CPU sheet test exists in `rusty_render_wgpu` but was skipped here (no adapter): CI's software Vulkan run is its first execution. The gallery was compiled, not run, in this environment. The old `paint::icons` callers in `rusty_render` and `rusty_term` are unchanged.

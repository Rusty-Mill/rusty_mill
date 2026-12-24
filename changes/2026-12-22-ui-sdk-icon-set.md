---
category: Added
changelog: rusty_ui::Icon, the stroke icon set as vector strokes, drawn in the host gallery (card #1891).
---
## 2026-12-22 - rusty_ui icon set (card #1891)

- **Added:** `rusty_ui::Icon` (21 pack icons) with `Icon::stroke(x, y, size, width, color) -> Item::Stroke`, built on `rusty_render`'s vector items. The existing `rusty_render::paint::icons` path constants stay the single source; no duplicated geometry. The host gallery draws the whole set along its bottom edge.
- **Known limitations:** tests prove each stroke item is pixel-identical to `Pixmap::icon` and that `Icon::bounds` holds every painted pixel at fractional, thin, wide and mirrored sizes (native and WASI). A GPU-against-CPU sheet test exists in `rusty_render_wgpu`; CI's ordinary test job has no adapter, so there it skips; a new step in the software-Vulkan job now runs the whole golden file with an adapter required (`RUSTY_RENDER_WGPU_REQUIRE=1`), so a missing adapter fails the job. The step runs when the frame-budget job does (changes to `rusty_render_wgpu` or what it depends on). The gallery wraps the set to the window width (tested as a pure layout function); it was compiled, not run, here. The old `paint::icons` callers in `rusty_render` and `rusty_term` are unchanged.

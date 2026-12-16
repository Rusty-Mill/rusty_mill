---
category: Added
changelog: New rusty_render_wgpu crate draws rusty_render scenes on the GPU with wgpu 31, and Wheelhouse can paint the Mill Board tab through it behind the `gpu` feature, falling back to the CPU backend.
---
## 2026-12-16 - rusty_render_wgpu: the Mill Board tab on wgpu

- **Added:** `rusty_render_wgpu` (Wheelhouse Rust UI pilot slice G4, card #1833). WGSL pipelines for quads and borders (by distance, as the CPU painter), glyphs (a shelf-packed atlas read texel for texel) and images, drawn in paint order from one instance buffer. Device loss, device errors, a full atlas and an oversized target come back as `Error` values, and `Presenter` handles a resized, covered, outdated or lost window surface. Golden tests draw one scene with both backends and require every channel within 2 levels (1 level over all but a handful of pixels). Wheelhouse gains a `gpu` feature: the board tab is drawn offscreen on the GPU and read back into the pixmap the window already presents, and any failure, a GPU that does not finish reading a frame back within 2 s (`Error::Timeout`), or no adapter, draws it on the CPU instead, for good, without tearing the stalled renderer down on the paint path. `WHEELHOUSE_GPU=0` keeps the CPU backend.
- **Changed:** `rusty_board_ui::paint::scene` returns the board tab's scene and size; `paint` is unchanged in its result. The new third-party dependency is wgpu 31 (D1143), beside the wgpu 22 and 29 the workspace already holds for `rusty_term` and `rusty_llama`.
- **Known limitations:** Native only: no web build yet. Wheelhouse reads the GPU frame back rather than presenting it to the window surface, because the window is `rusty_term`'s; `Presenter` is the direct path and is not yet exercised by a window.

---
category: Changed
changelog: Extracted the CPU pixel layer from rusty_term's GUI into the new rusty_render crate (no behaviour change, builds for wasm32).
---
## 2026-12-15 - Extract the rusty_render crate from rusty_term's GUI

- **Changed:** `Pixmap`, `Rect`, icons, `UiText` with its Instrument Sans faces, widgets, chrome colours and the `rusty_font` glyph rasteriser move from `rusty_term::gui` into the new `rusty_render` crate (Wheelhouse Rust UI pilot slice G1, card #1830). `rusty_term::gui` re-exports them, so paths and behaviour are unchanged. The crate does no I/O and builds for `wasm32-unknown-unknown`.
- **Known limitations:** Nothing consumes `rusty_render` outside `rusty_term` yet; the scene, tree and wgpu backend are later slices.

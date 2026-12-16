---
category: Added
changelog: rusty_render gains a typed scene, a flex-subset layout tree with hit-testing and focus, and a CPU backend that draws scenes (no behaviour change elsewhere).
---
## 2026-12-15 - rusty_render scene, flex layout, hit-test and focus

- **Added:** `rusty_render::{Scene, Item, Node, compose, Frame, Focus}` (Wheelhouse Rust UI pilot slice G2, card #1831). A `Node` tree of rows and columns with gap, padding, grow and fixed sizes composes into a `Frame`: the scene in paint order, hit targets and the focus order. `Scene::paint` draws it with the existing CPU `Pixmap`. Golden tests cover layout rects, hit-testing, focus walking and a pinned pixel fingerprint.
- **Known limitations:** The flex subset does not shrink, wrap, scroll or clip, and text is one line. Nothing uses it yet; the board view and the wgpu backend are later slices.

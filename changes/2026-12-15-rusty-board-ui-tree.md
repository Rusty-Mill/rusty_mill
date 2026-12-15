---
category: Changed
changelog: The Mill Board tab is now a tree (`rusty_board_ui::paint::view`) drawn through rusty_render's scene, with layered children, insets and borders added to the layout (pixel-identical to before).
---
## 2026-12-15 - Mill Board view returns a tree

- **Changed:** `rusty_board_ui::paint::view` builds the Mill Board tab as a `rusty_render::Node` tree and `paint` composes it and draws the scene with the CPU backend, in place of the hand-placed `Pixmap` calls (Wheelhouse Rust UI pilot slice G3, card #1832, second PR). `rusty_render` gains `Node::stack` (layers), `Node::inset` and `Node::border`, and an `Item::Border`. Golden tests pin the painted pixels of six board states at three scales, wide and narrow, taken from the old painter before this change; they pass unchanged.
- **Known limitations:** The tab is still read-only and has no hit ids or focus targets yet; the browser host is a later slice.

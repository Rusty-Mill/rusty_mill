---
category: Changed
changelog: Input routing, Focus and Skin move from rusty_render to rusty_ui; Frame::route becomes the rusty_ui::Route trait (card #1890).
---
## 2026-12-22 - Move routing, Focus and Skin to rusty_ui (card #1890)

- **Changed:** `Input`, `Key`, `Act`, `Msg`, `Focus` and `Skin` now live in `rusty_ui`. `Frame::route` is the `rusty_ui::Route` trait method (an inherent impl cannot live outside `rusty_render`); call sites import the trait. Callers updated: `rusty_render_host`, `rusty_board_ui`, `rusty_board_web`, `rusty_render_wgpu` tests, `rusty_term` (`gui` feature, now depends on `rusty_ui`). No behaviour change; tests moved with the code and goldens pass.
- **Known limitations:** `Node::scroll`, `Frame::scrolls` and the scroll clip stay in `rusty_render` because layout and culling need them; moving them is a further design step. `rusty_render::{Input, Key, Act, Msg, Focus, Skin}` are gone (public API change).

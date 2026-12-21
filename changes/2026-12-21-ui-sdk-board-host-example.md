---
category: Added
changelog: "rusty_board_ui: a `host` example runs the Mill Board view on the native rusty_render_host, over sample cards, as the second app on the host (card #1863)."
---
## 2026-12-21 - Board view on the native host

- **Added:** `cargo run -p rusty_board_ui --example host` opens the board view (columns, cards) in a winit window drawn by the CPU presenter. A click picks a column or a card through `Frame::route` and `paint::Target`. The cards are fixed samples: no board is read or written.
- **Added:** dev-dependencies of `rusty_board_ui`: `rusty_render_host` (feature `softbuffer`) and `winit` 0.30 (the version the host already uses). Nothing ships in the library.
- **Why:** card #1863 acceptance asks for two apps on the host; this is the second after the gallery.
- **Known limitations:** Ran on Xvfb only (no GPU or window manager here): the board drew and a click on the second card picked it. The host delivers pointer messages only, so the board's key hints do nothing and the wheel does not reach it. Wasm and library size are unchanged.

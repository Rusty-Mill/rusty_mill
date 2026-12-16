---
category: Changed
changelog: The Mill Board tab's reads, parsers, controller and painter moved from Wheelhouse into the new rusty_board_ui crate (no behaviour change, builds for wasm32).
---
## 2026-12-15 - Extract rusty_board_ui from Wheelhouse

- **Changed:** `Read`, `Write`, the reply parsers (`view`), the controller (`tab`), the CPU painter (`paint`) and `Reply` move from `wheelhouse/src/board` into the new `rusty_board_ui` crate (Wheelhouse Rust UI pilot slice G3, card #1832, first PR). Wheelhouse keeps `board/host.rs` and the board client runner. The painter still draws into a `Pixmap` through `rusty_render`; the tree-returning `view()` is a following PR. The crate does no I/O and builds for `wasm32-unknown-unknown`.
- **Known limitations:** Two tests moved with their subject: the client argv test now lives in `lel/feed.rs`, and the host's "names no op" check in `board/mod.rs`.

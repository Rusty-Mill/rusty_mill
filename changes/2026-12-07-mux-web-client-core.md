---
category: Added
changelog: rusty_mux_web, the web client's wasm core (C15 W1): decodes a block's checkpoint and output into a cell buffer, built for wasm32.
---
## 2026-12-07 - Web client core (C15 W1)

- **Added:** `rusty_mux_web`, a `cdylib` + `rlib` crate that turns one block's connection bytes into a cell buffer for a canvas, with a plain C ABI and no third-party dependency. CI builds it for `wasm32-unknown-unknown`. Native tests round-trip a server checkpoint and live output through any split of the stream.
- **Known limitations:** no handshake, input, reconnect, clusters, links, images or history yet (W2 to W4).

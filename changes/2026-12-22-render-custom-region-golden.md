---
category: Added
changelog: rusty_render: golden for a custom-paint region between the tree's two halves (card #1862).
---
## 2026-12-22 - rusty_render custom-region golden

- **Added:** a pixel golden for `Node::custom` and `Frame::around`: the app's own paint lands between the two halves of the scene and what the tree draws after it stays over it. It runs in the existing native and wasm32-wasip1 `cargo test -p rusty_render` jobs.
- **Known limitations:** the wasm size delta of `Node::custom` is not measured. No new public API.

---
category: Changed
changelog: CI runs the rusty_render tests, goldens included, on wasm32-wasip1 under Node, so the glass fallback fingerprint is checked against native (card #1841).
---
## 2026-12-16 - rusty_render tests on wasm32 in CI

- **Changed:** A `render_wasm` plan flag, selected when `rusty_render` is affected, runs `cargo test -p rusty_render --target wasm32-wasip1` in the existing web wasm32 job. A 10-line Node script (`crates/libs/ui/rusty_render/tests/wasi_run.mjs`) is the cargo target runner, using Node's built-in WASI. No new dependency.
- **Checked:** all 56 tests pass on wasm32-wasip1 locally, with the same glass fingerprint as native.
- **Known limitations:** Only the CPU renderer is covered; `rusty_render_wgpu` needs a GPU and is not built for wasm here.

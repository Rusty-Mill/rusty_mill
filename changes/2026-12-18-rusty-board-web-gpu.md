---
category: Added
changelog: true
---

## 2026-12-18 - Mill Board in a browser: the WebGPU rung (card #1834)

The Mill Board page now draws with WebGPU when the browser has it. `rusty_board_web_gpu` is a second wasm module, loaded only when `navigator.gpu` exists: the same `rusty_board_web` host, drawn by `rusty_render_wgpu` straight onto the canvas. A browser or machine without WebGPU, or one that loses the device mid-session, carries on with the CPU canvas on a fresh canvas element; the page's label shows which rung is live. The wasm-bindgen family (`wasm-bindgen`, `web-sys`, `js-sys`, `wasm-bindgen-futures`) is added for this crate and for `rusty_render_wgpu`'s wasm32 target only (D1146). It is 231 KB gzipped, downloaded on demand, so the CPU module's size is unchanged. CI builds it, runs wasm-bindgen from its checksummed release and uploads the result.

Checked in headless Chromium on software Vulkan (SwiftShader): the columns draw and arrow keys move between them. WebGL2 is not in this change. The board still needs to serve the wasm directory.

The page's rung switch and read pump live in `www/driver.js`, tested by `tests/driver_test.mjs`: the switch to the CPU canvas happens once, and a read still out on the lost rung is dropped, not handed to the new host.

If neither rung can start (for example the CPU module fails to load after the GPU was lost), the page says so and offers a reload instead of staying blank. A browser that exposes WebGPU but fails to start it downloads both modules (about 403 KB gzipped combined).

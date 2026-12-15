---
category: Added
changelog: Design note for one Rust Mill Board UI on wgpu, native in Wheelhouse and WASM in the browser, with CPU and canvas 2D fallbacks (card #1802).
---
## 2026-12-14 - Wheelhouse Rust UI pilot design note

- **Added:** `docs/projects/wheelhouse/RUST-UI-PILOT.md`: wgpu as the render target with CPU and canvas 2D fallbacks, scene and controller split, proposed crate split, browser access and auth, fate of the web UI, slices G0 to G7. Docs only.
- **Known limitations:** Nothing is built. Crate creation, dependency changes, phase execution and carding are each gated to their own PR; UI replacement is a later decision. Sizes and timings are unmeasured until slice G0.

---
category: Added
changelog: rusty_render gains Item::Stroke (lines, polylines, bezier paths, transforms, hit-test) on the CPU and wgpu backends.
---
## 2026-12-22 - Vector strokes in rusty_render

- **Added:** `Item::Stroke`, `vector::Transform`, `path_lines`, `coverage`, `hit` and `bounds`. One coverage rule draws the CPU and wgpu pixels; the wgpu batch emits one-pixel quads at that coverage, so no shader changed. A stroke honours `Item::Clip`.
- **Known limitations:** no filled paths yet and no per-pixel shader stroke (large strokes cost one instance per covered pixel); the wasm size delta is not measured.

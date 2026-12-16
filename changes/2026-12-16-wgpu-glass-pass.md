---
category: Added
changelog: rusty_render_wgpu draws Glass with a real backdrop blur, edge refraction and rim light, and steps down to the translucent fallback when frames run slow (glass L2, card #1842).
---
## 2026-12-16 - wgpu glass pass

- **Added:** A glass pass in `rusty_render_wgpu`. Scenes with `Item::Glass` render to an offscreen texture, a two-level blurred copy of the backdrop is built (scissored to the glass bounds), and each glass run samples it with refraction, red/blue dispersion, tint and rim. The result is blitted to the caller's target. Scenes without glass keep the single-pass path. New `Quality` and `Governor`: three consecutive frames over 18 ms (`Gpu::frame_took`) drop to `Quality::Fallback`, the L1 translucent fill, which matches the CPU backend.
- **Tests:** blur softens a striped backdrop while pixels outside the panel match the CPU; opacity 1.0 shows the tint; the fallback matches the CPU. The old GPU-equals-CPU glass test is replaced, since real glass no longer matches the fallback.
- **Details:** Overlapping panels each capture their own backdrop; the backdrop keeps its alpha, so glass over a transparent target stays see-through; blur 0 shows the scene as drawn; refraction is clamped to 24 px, which the capture margin is sized for.
- **Known limitations:** The governor never steps back up on its own. Frame cost was measured only on software Vulkan (L0); real-GPU timing is still open. No tab paints glass yet (card #1845).

---
category: Added
changelog: rusty_term's GPU window can run a user WGSL post-process shader (`[window] shader`).
---
## 2026-12-10 - rusty_term: custom post-process shader

- **Added:** `[window] shader = "file.wgsl"` (C61 T7, card #1542). The file defines `fn post(color: vec4<f32>, uv: vec2<f32>) -> vec4<f32>` and may use `fx.size`, `fx.time` and `sample(uv)`. The GPU renderer (`--gpu`, built with `gui-gpu`) draws the frame offscreen and runs `post` over it. WGSL only, no new dependency (GLSL stays behind Q76).
- **Failure is safe:** a missing file, a compile error or the CPU renderer leaves the window unshaded and shows a "Shader not applied" notice with the first line of the compiler's message. Saving the config reapplies the shader; editing the shader file alone does not.
- **Known limitations:** `color` is linear in the surface's format. `fx.time` advances only when the window repaints, so a shader does not force extra frames. No settings-page row yet.

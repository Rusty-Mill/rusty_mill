---
category: Added
changelog: rusty_render gains a Glass scene item and Material, drawn as a translucent fill with a rim on the CPU backend and on rusty_render_wgpu (glass L1, card #1841).
---
## 2026-12-16 - Glass scene item and translucent fallback

- **Added:** `Item::Glass` and `Material` in `rusty_render`. The CPU backend draws a translucent tint over what is behind it with a 1-px rim and no blur (D1132); `rusty_render_wgpu` draws the same fallback, and the quad shader now takes an alpha in `b.w`. Tests: CPU behaviour and a stable fingerprint, and GPU against CPU within 2 on a board with two glass panels.
- **Known limitations:** No backdrop blur or refraction yet: `blur` and `refraction` are carried but unused until the wgpu glass pass (card #1842). No tab paints glass yet (card #1845). The wasm golden is not added here.

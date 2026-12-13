# C61 split: client themes, materials, fonts, shaders

Card #690, mux capability C61, [REX-APP](../mux/REX-APP.md) I5-I8. Nano's go: 2026-11-16T16:55:14Z, "Go on arc 2, with parallel threads where possible" (project thread message cmsg_014f6o52E2iAAAgMm9v8hh1wNtrnLSr7cdo9rznPtFB8zQ). Every child is a Mill Board card with parent #690. Design review: `rusty-term-design-expert`, 2026-11-16. Rows: gui-design D73-D76, Q74-Q76; handoff D297-D302.

Already in `rusty_term`: `theme` presets and `theme_auto/dark/light`, `minimum_contrast`, `opacity` (GPU only), `font`, bold/italic faces, `font_fallback` (one file), `ligatures`. `wgpu` 22 is already a dependency of `gui-gpu`.

## Children

| Card | Child | Frames | Paths | Needs |
|---|---|---|---|---|
| T1 (#1534) | Theme model, TOML theme files, live reload, accent hook (D34, D35 sweep over every theme) | no | CPU + GPU | nothing; its schema is the contract for T2, T3, T5 |
| T2 (#1535) | Import Ghostty (key=value) and iTerm2 (`.itermcolors` plist) into T1 files; pure parser, hand-written, no plist crate | no | n/a | T1 schema |
| T3 (#1536) | Contrast audit: `minimum_contrast` on CPU and GPU, chrome exempt (D76). Settings row moves to T5 | no | CPU + GPU | nothing |
| T4a (#1537) | Fonts: fallback chain (list), weight, line height, letter spacing; cell-metric check on both paths | no | CPU + GPU | nothing |
| T4b (#1538) | Font settings rows on the Terminal page (D30) | yes | CPU + GPU | T4a, frames |
| T5a (#1539) | Frames: theme picker with preview, light/dark pairing, contrast row | yes (artifact canvas, D121) | n/a | nothing |
| T5b (#1540) | Theme settings UI built from T5a | yes | CPU + GPU | T1, T3, T5a |
| T6 (#1541) | Materials: opacity plus blur, visible fallback. Scope per Q75 | yes | GPU only, OS-dependent | T5b, frames |
| T7 (#1542) | Custom post-process shaders, WGSL, safe failure to unshaded | minimal | GPU only | Q76 answered (D1085), in PR #2300 |

## T7 as built

`[window] shader = "file.wgsl"` (GPU only: run with `--gpu`). The file defines `fn post(color: vec4<f32>, uv: vec2<f32>) -> vec4<f32>`; it may read `fx.size`, `fx.time` and `sample(uv)`. The frame renders offscreen, then `post` runs over it (`gui/postfx.rs`). A missing file, a compile error or the CPU renderer leaves the window unshaded and shows a "Shader not applied" notice. Applied at launch and on config save. WGSL only, no new dependency; Q76 still decides GLSL.

## Build order

T1, with T3 and T4a beside it, then T2 and T4b, then T5a and T5b, then T6, then T7 if shipped. Safe to run in parallel now: T1, T3, T4a; T2 once the T1 schema merges. Frames for T5 and T6 are one canvas session (gui-design D121-D125).

## Gates

- No new dependency or lockfile change in T1-T6. T7 with GLSL (naga `glsl-in`) needs Nano's approval (Q76).
- Each child ships tests and dark + light, CPU + GPU screenshots (GPU-only children: GPU only, with the CPU fallback shown).
- C61 is done in CAPABILITIES when T1-T6 land and T7 has landed or Nano has declined it (Q76). T7 is the only optional child.

## Questions for Nano (interim choice in brackets)

- Q74: in-app colour customizer, or pick, preview and pair only? [pick only; edit the file by hand]
- Q75: materials as opacity plus blur only, or named pane styles? [opacity plus blur]
- Q76: ship shaders at all, WGSL only or GLSL? Answered: WGSL only, ship (D1085, Nano 2026-12-13). GLSL is not planned.

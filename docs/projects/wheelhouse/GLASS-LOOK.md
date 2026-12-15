# Wheelhouse: glass as a core look (design note)

Design only. No code, no new crate, no dependency. Direction: glass is a core look of
Wheelhouse app tabs (D1131, stated). Where glass applies is open (Q1020); this note
recommends and marks every part that waits on it. Facts read from the repo and
rust-glass on 2026-12-15.

Builds on the render layer ([GPUI-RENDER-LAYER.md](GPUI-RENDER-LAYER.md), D1125, PR 2392). If
that PR has not merged, read this as an addition to it.

## What "glass" means here

A surface that bends, blurs and tints what is drawn behind it, with a rim light and a soft
shadow. Prior art: [rust-glass](https://github.com/MasterKPG/rust-glass) (v0.4.0, MIT OR
Apache-2.0, wgpu 30, native only). **Ideas only: no code and no dependency is taken.** Its
stack (winit, cosmic-text, wgpu 30, native only) does not fit D1125, and its widgets and layout
duplicate ours. If a snippet is ever pasted, check the licence header and add attribution.

## Design

1. **One new scene primitive, `Glass`**: a rounded shape plus a `Material` (blur radius,
   refraction, tint, rim light, shadow). Painters emit it like a quad. Views never see a backend.
2. **Only `rusty_render_wgpu` draws it.** Per frame: draw the scene below the glass into a
   texture, copy and downscale the region behind each glass shape into a short blur chain, then
   draw the glass from a signed distance to its outline (blur mixes two levels so the radius can
   animate; refraction samples inwards along a rounded bevel). Glass that does not overlap
   shares a pass. Shaders are **WGSL only** (rusty_term Q76 / D1085).
3. **The CPU and canvas backends draw a translucent fill** (tint over a solid backdrop colour,
   rim line, no blur). This is the fallback-ladder rung from D1125, and it is the only fallback:
   no fake blur. Fidelity is Q1020.
4. **Glass over glass** works because the scene is ordered: later glass samples what earlier
   glass drew. Cap the depth (two layers) until a view needs more.
5. **Terminal cells never become glass.** They stay on the cell grid and `rusty_term::gui::gpu`
   (Nano, 2026-12-07). A glass sheet may overlap a terminal pane only as an overlay that leaves
   the grid unchanged (rusty_term D90: cells cannot blur).

## Motion

Springs for everything that moves, so a motion can be interrupted or retargeted without a
jump and looks the same at any frame rate. Two numbers per spring (response, damping); a
spring stops when its change is no longer visible, so the window goes idle sooner. A pure
function of time and target, so it is golden-testable without a GPU. Written by us in
`rusty_render`; no dependency. Reduced motion snaps (rusty_term D27, D50 to D52).

## Accessibility and settings

- Reduced transparency: glass draws as an opaque tinted panel. Increased contrast: opaque panel
  with a visible edge. Reduced motion: springs snap. All three are theme flags read from the OS
  with no new crates (as rusty_term D27 does), with a manual override on the Accessibility page.
- Text on glass keeps the 4.5:1 floor, controls and focus ring 3:1 (rusty_term D17, D27),
  measured against the worst backdrop the glass can sit over, not the average.
- Tint comes from the existing dark and light tokens (rusty_term D5, D25). **No new colours.**
- The Window page's opacity and background-blur controls (rusty_term D75, D125) are the terminal
  window; they stay separate from `Glass`. Named material presets wait for rusty_term Q75.

## Speed and tests

- **Quality step:** when the GPU cannot keep up, drop shadows first, then draw large blurred
  glass at half resolution, then fall back to the translucent fill. Chosen from measured frame time.
- **Damage tracking:** redraw only the changed region (glass widens it by its blur radius). A
  still frame costs close to nothing; frames are scheduled on demand, as in D1125.
- **Frame budget in CI:** GPU time, passes and allocations per fixed scene, failing a PR that is
  more than 15 percent worse than its base. This also guards the "two renderers drift" risk.
- **Golden images:** the translucent fallback is bit-exact on native and wasm. The wgpu glass
  is compared with a tolerance. A headless renderer with scripted input and fixed time steps
  drives both.

## Where glass applies (Q1020, open)

Recommended: **chrome only**, meaning the tab strip, side bars, sheets, popovers and toasts, in
both themes. Dense text (board cards, portfolio tables, the Markdown editor) stays on opaque
surfaces so the contrast floor holds, and it is the cheapest choice to reverse. Alternatives:
the same with an opaque CPU fallback, or glass on content panels too. Nothing below depends on
the answer except which painters emit `Glass`.

## Slices (not carded)

Each is one PR; docs and code never share one. They slot after D1125's G0 to G4.

| Slice | Content |
| --- | --- |
| L0 | Spike, throwaway: one glass panel over a gradient in `rusty_render_wgpu` on native. Report GPU time on integrated graphics at 1080p and 4K, and the web size added by the blur chain |
| L1 | `Material`, the `Glass` primitive, the translucent CPU fallback and its golden test. No wgpu |
| L2 | wgpu glass pass: backdrop capture, blur chain, shape shader, quality step |
| L3 | Springs and the reduced-motion, reduced-transparency and contrast flags |
| L4 | Frame budget in CI and damage tracking |
| L5 | Apply to the chrome of the Mill Board tab, behind the Q1020 answer |

## Risks

| Risk | Mitigation |
| --- | --- |
| Backdrop capture cost on integrated GPUs, worst at 4K | L0 measures first; blur from a lower chain level; quality step |
| WebGL2 or WebGPU limits on the capture pass | Fallback ladder keeps the translucent fill; L0 reports it |
| Readability of text on moving backdrops | Opaque content surfaces (recommendation above); worst-case contrast tests |
| Look drifting between backends | One scene, one material source, shared goldens |
| Scope creep into a widget kit | Only primitives and a material; widgets stay ours and stay minimal |

## Questions

Q1020: which surfaces are glass, light as well as dark, and how faithful the fallback is.
Answers are recorded in remind-me, not here.

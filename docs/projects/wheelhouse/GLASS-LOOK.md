# Wheelhouse: glass as a core look (design note)

Design only. No code, no new crate, no dependency. This note is a **proposal**; it
authorizes no implementation. Decisions it relies on are cited, not restated: D1131 (glass is a
core look) and D1132 (where it applies and the fallback; remind-me `mem_b9105ca96c7b4b3bb3bcff9b00799d16`,
D1131 is `mem_85633215c3954560afeed830e5fc741b`). Q1020 is answered by D1132.

The renderer contract is [RUST-UI-PILOT.md](RUST-UI-PILOT.md) on `main` (wgpu target, CPU and
canvas fallbacks, crates `rusty_render` and `rusty_render_wgpu`; approvals D1125, `mem_91d4bb602c634429b43ae368ef0cef60`).
Everything below is this note's proposed extension to it, checked against it on 2026-12-15, and
a "Proposal" label means it is not decided. rust-glass facts were read on the same date.

## What "glass" means here

A surface that bends, blurs and tints what is drawn behind it, with a rim light and a soft
shadow. Prior art: [rust-glass](https://github.com/MasterKPG/rust-glass) (v0.4.0, MIT OR
Apache-2.0, wgpu 30, native only). **Ideas only: no code and no dependency is taken.** Its
stack (winit, cosmic-text, wgpu 30, native only) does not fit the pilot's renderer contract, and its widgets and layout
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
   rim line, no blur). This is the CPU rung of the pilot's fallback ladder. Fidelity: D1132.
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
  still frame costs close to nothing; frames are scheduled on demand, as in the pilot note.
- **Frame budget in CI:** GPU time, passes and allocations per fixed scene, failing a PR that is
  more than 15 percent worse than its base. This also guards the "two renderers drift" risk.
- **Golden images:** the translucent fallback is bit-exact on native and wasm. The wgpu glass
  is compared with a tolerance. A headless renderer with scripted input and fixed time steps
  drives both.

## Where glass applies

Decided in D1132; read it there. Proposal, not decided: each painter that emits `Glass` is
listed in the L5 card, and any surface not covered by D1132 stays opaque until Nano rules on it.

## Opt-in panel opacity (proposal; D1142)

The D1132 default does not change: glass on chrome, content panels opaque. D1142 (remind-me
`mem_91bf49511fae4861a709384e6398e191`) asks for an **opt-in, per-panel setting** so a content
panel or another surface can be made see-through. Details below are proposed, not decided.

- **Shape:** a per-panel `opacity` value on its material, from 1.0 (opaque, the default) down to a
  floor, stored in Wheelhouse's own settings and read by the painter that emits the panel. No new
  scene primitive: a panel with `opacity < 1.0` emits `Glass` (wgpu) or the translucent fill
  (CPU), the same two paths as chrome.
- **The setting (slice 2, card #1846):** `panel_opacity = "0.9"` (a quoted number, 0 to 1) in the
  `[wheelhouse]` section for every tab, or in `[board]` or `[portfolio]` for one tab; the
  tab's own value wins and absent means opaque. The Let Em Loose tab ignores it and stays opaque:
  its hybrid pixmap painter cannot hold 4.5:1 on a see-through panel (Q1062, open, non-blocking). It is the request: `Chrome::panel` clamps it to the
  tested floor (0.75 on the GPU path, 0.9 on the CPU path), and the two accessibility flags force
  opaque. A bad value is reported once and the panel stays opaque. Text on an opted-in panel is the
  primary colour only, as on the chrome bars, because `muted` does not hold 4.5:1 over the worst backdrop.
- **Where it can be set:** any app-tab panel (board cards, portfolio panels, the Markdown editor
  pane). One global default of "opaque", overridable per panel type, never per frame.
- **Terminal cells stay opaque by default**, and the grid stays on `rusty_term::gui::gpu`. A
  terminal pane's own opacity and background blur remain the Window-page controls (rusty_term D75,
  D125); this setting does not replace them. Making terminal cells see-through is a separate
  proposal that would need its own note and an answer from Nano.
- **Readability tradeoff:** text on a see-through panel sits on a moving backdrop, so contrast
  varies. Proposed guards: a floor on opacity chosen so the 4.5:1 text floor and 3:1 control floor
  (rusty_term D17, D27) hold against the worst backdrop (tested, not assumed); a stronger blur and
  a tint scrim behind text as opacity falls; the reduced-transparency and increased-contrast flags
  override the setting and force opaque; and the floor is **enforced**: a value below the tested
  floor of the active backend is clamped to it (the setting shows the clamped value), so the
  contrast guarantee holds for every selectable value. There is no warning state.
- **Cost:** every transparent panel is one more backdrop capture and blur. The quality step drops
  opted-in content panels to opaque before it touches chrome: `Quality` is `Glass`, then
  `ChromeOnly` (panels opaque, chrome still blurred), then `Fallback`; three slow frames in a row
  step down one level, and it does not step back up by itself. Only a tab with an opted-in panel
  times its GPU frames, so the default tabs behave as before.
- **Fallback:** the CPU path draws a translucent fill over a solid tint with no blur, so text on
  it is the weakest case; for content panels the floor is higher there.

## Slices (not carded)

Each is one PR; docs and code never share one. They slot after the pilot's G0 to G4.

| Slice | Content |
| --- | --- |
| L0 | Spike, throwaway: one glass panel over a gradient in `rusty_render_wgpu` on native. Report GPU time on integrated graphics at 1080p and 4K, and the web size added by the blur chain |
| L1 | `Material`, the `Glass` primitive, the translucent CPU fallback and its golden test. No wgpu |
| L2 | wgpu glass pass: backdrop capture, blur chain, shape shader, quality step |
| L3 | Springs and the reduced-motion, reduced-transparency and contrast flags |
| L4 | Frame budget in CI and damage tracking |
| L5 | Apply to the chrome of the Mill Board tab, per D1132 |
| L6 | Opt-in per-panel opacity: setting, worst-backdrop contrast tests, quality-step order (D1142) |

## Risks

| Risk | Mitigation |
| --- | --- |
| Backdrop capture cost on integrated GPUs, worst at 4K | L0 measures first; blur from a lower chain level; quality step |
| WebGL2 or WebGPU limits on the capture pass | Fallback ladder keeps the translucent fill; L0 reports it |
| Readability of text on moving backdrops | Opaque content surfaces (recommendation above); worst-case contrast tests |
| Look drifting between backends | One scene, one material source, shared goldens |
| Scope creep into a widget kit | Only primitives and a material; widgets stay ours and stay minimal |

## Questions

None open for this note.

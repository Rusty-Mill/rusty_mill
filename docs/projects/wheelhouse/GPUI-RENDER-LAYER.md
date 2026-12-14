# Wheelhouse: a first-party, GPUI-style render layer (design note)

Design only. No code, no new crate, no dependency added. Status: the direction and all eight
questions below are **approved by Nano (D1125, answers Q1017)**. That approves the design, not any
build step: each crate, each dependency change and each card still goes through its own PR, and
nothing is carded yet. Direction is Nano's (project thread cmsg_01Kb6QkF4682cDRBLBgAVcwZUBEpugNWXxKqBZmvvCQSFf,
2026-12-14).  Facts were read from the repo on 2026-12-14.

## Summary

Build Wheelhouse's UI the way Zed builds its own: a small GPU-first Rust UI framework, owned by
us, not a dependency on `gpui`. One codebase draws through wgpu on native (Vulkan, DX12, Metal)
and in the browser (WebGPU, WebGL fallback) as WASM. Mill Board's tab is the pilot.

This **amends** the open design note [PR 2381](https://github.com/Rusty-Mill/rusty_mill/pull/2381)
(`RUST-UI-PILOT.md`, card #1802). It keeps most of it and changes three things:

| PR 2381 says | This note proposes |
| --- | --- |
| Present the CPU `Pixmap` with canvas 2D; wgpu "stays an option" | wgpu is the **target** backend. The CPU pixmap path stays as the **fallback** (no GPU, no WebGPU or WebGL) |
| Three crates: `rusty_pixels`, `rusty_board_ui`, `rusty_board_web` | `rusty_pixels` becomes the CPU backend inside a render crate, `rusty_render`; a second crate holds wgpu. `rusty_board_ui` and `rusty_board_web` are unchanged |
| Painters write pixels directly | Painters emit a **scene** (typed primitives). A backend draws it |

Everything else in 2381 stands: same-origin serving, token held by the JS shim, `ui.html` kept
until write parity (#1798), read-only pilot, accessibility mirror. If Nano approves this note,
2381's text is edited to point here before it merges; if he rejects it, 2381 stands as written.

## What we take from GPUI, and what we change

GPUI is Apache-2.0 (also noted in `docs/research/RUSTY-TERM-PERF-BACKLOG.md`). This repo is
`MIT OR Apache-2.0`, so licences are compatible, but we **copy no code**: ideas only, written
from our own design. Before anyone pastes even a snippet, check the file's licence header and
add attribution. (Zed the application is a different licence from the `gpui` crate; do not
assume.) Reference reading is already in the repo: `crates/apps/nexus/experiments/zed-frontend-analysis.md`.

| GPUI idea | Take | Change |
| --- | --- | --- |
| Element tree rebuilt each frame, with layout caches kept (immediate in feel, retained underneath) | Yes, as a **pure function** `view(&Model) -> Tree` | Our controllers are already pure (`Read` in, next `Read` out). The tree is data, so it can be golden-tested without a GPU |
| Three phases: prepaint (layout), paint (scene), present | Yes | Present is a backend port, so CPU, wgpu and canvas share the first two phases |
| Scene of typed primitives (quads, glyph runs, images, shadows, paths) batched per kind | Yes. Start with quads, glyph runs, images | Paths and shadows only when a view needs them |
| Dispatch tree built during paint for hit-testing, focus and key routing | Yes | One focus owner per tab; the tab seam from #1705 stays |
| Glyph atlas, glyphs rasterised once and drawn as instanced quads | Yes (the terminal already has one: `gui/gpu.rs`) | Rasterise with `rusty_font` on every target, not the OS. The browser has no OS text, and one rasteriser makes native and web pixels comparable |
| Taffy flexbox for layout | Yes in shape | A small first-party flex subset (row, column, gap, grow, padding), because a layout crate is a new dependency (rusty_term D23) |
| `Entity<T>` map, subscriptions, async executor, 120 fps loop | **No, not yet** | No abstraction before two call sites. State stays owned by the tab. Frames are scheduled on demand (a dirty flag and one request-frame call), not a fixed loop; on the web, `requestAnimationFrame` only while dirty |
| Native-only platform layer | No | The platform edge is a port: winit and softbuffer today, a JS shim in the browser |

## Crate boundary

The render layer knows pixels, text, layout and input. It knows nothing about boards, cards,
tokens or terminals. Dependencies point inward only (ports and adapters).

| Crate (proposed names) | Holds | Depends on |
| --- | --- | --- |
| `rusty_render` | Scene, element tree, flex layout, hit-test and focus, theme tokens, text interface, frame scheduling, **CPU backend** (today's `Pixmap`, `Rect`, icons, `UiText`, widgets, `Chrome` from 2381's `rusty_pixels`). No I/O, no wgpu | `rusty_font`, `rusty_term_core` (theme only; to be reconsidered) |
| `rusty_render_wgpu` | wgpu backend: pipelines (WGSL), glyph atlas, instanced draws, surface handling, device loss | `rusty_render`, `wgpu` |
| `rusty_board_ui` | Mill Board `Read`, parsers, controller, a `view()` that returns a tree. As in 2381 | `rusty_render`, `rusty_json` |
| `rusty_board_web` | `cdylib` host: canvas, input, `fetch`, accessibility mirror. As in 2381 | `rusty_board_ui`, `rusty_render_wgpu` |

Splitting wgpu out keeps the core cheap to build and check for `wasm32`, and lets the CPU path
ship as a small bundle. `rusty_term::gui` re-exports moved types so nothing downstream changes.

Out of scope and unchanged: terminal cells stay on the cell grid and on `rusty_term::gui::gpu`
(Nano, 2026-12-07: only app tabs are pixel-based). The sovereign `rusty_gpu` and `rusty_gui`
crates (no_std CPU rasteriser, OS windowing; optional dependencies of `rusty_term`) are not
used or replaced. Whether the new crate should ever wrap them is a later question.
(2381 says they have no callers in `rusty_term`; they are optional dependencies there, so
that sentence needs a correction.)

## wgpu and WASM plan

- **Native:** wgpu is already in the repo (v22, optional `gui-gpu`, terminal cells). A Wheelhouse
  tab gets the same device and draws its scene to a texture or the shared surface. No new
  dependency for native.
- **Web:** wgpu on `wasm32` picks WebGPU where the browser has it and WebGL2 otherwise. Expect
  to need a **newer wgpu than 22** and wasm glue. Both are gated by rusty_term D23 and rusty_term D302 (lockfile
  and toolchain changes), and the web glue conflicts with the `rusty_mux_web` precedent of plain
  `extern "C"` and no `wasm-bindgen` (rusty_term D440). These are questions, not assumptions.
- **Fallback ladder:** WebGPU, then WebGL2, then the CPU backend presented with canvas 2D
  (the plan in 2381). The ladder also gives a safe answer to "what if wgpu's wasm build is too
  big". Native: wgpu, then the existing softbuffer CPU path.
- **Shaders:** WGSL, written by us, a handful of pipelines (quad, glyph, image).
- **Proof of parity:** a golden image of one fixed board reply from the CPU backend on native
  and wasm (bit-exact), and from the wgpu backend (within a tolerance) on native and web.

## Risks

| Risk | Why it bites | Mitigation |
| --- | --- | --- |
| **Text rendering** | `rusty_font` rasterises glyphs; we have not shown shaping (ligatures, bidi, complex scripts), subpixel positioning, fallback fonts or atlas eviction. The pilot UI is Latin and the two embedded Instrument Sans files | Pilot with Latin only and say so. Keep a text interface so a shaper can slot in later. Adding cosmic-text or swash is a dependency question, only on a measured need. The Markdown editor tab (#1799) is the real test, not Mill Board |
| **Accessibility** | A canvas has no DOM: no screen reader, find-in-page or selection. Native has `accesskit` already | Web: hidden DOM mirror generated from the same tree (the tree is data, so this is feasible), as 2381 slice P5. Native: feed the tree to `accesskit`. Do not call the web build a replacement for `ui.html` until the mirror ships |
| **First-load size** | wgpu's wasm build, its shader compiler path and fonts (137 KB) add up; `ui.html` is one small file | Measure first (spike G0). Set a size budget with Nano. Ship compressed, lazy-load the wgpu backend, and let the CPU backend load first. Cut features until budget holds |
| **WebGPU availability** | Not in every browser or version, and WebGL2 has weaker limits | The fallback ladder; test all three rungs in CI where possible |
| **Scope creep into a general toolkit** | GPUI took years | Pilot surface only: lists, text, bars, buttons, scrolling. Anything else needs a second real caller |
| **Two renderers drifting** | CPU and wgpu paint differently | One scene, shared golden tests, one theme source |
| **Input** | IME, touch, clipboard, high-DPI on web | As 2381: deferred, listed as a known gap |

## Overlap with the board, and what this changes

| Item | Relation |
| --- | --- |
| #1802 (this pilot) | **Amended**, not superseded. Slices P0 to P6 are not carded yet (Wheelhouse priority row is in PR 2381), so nothing is thrown away |
| #1706 Mill Board tab | Its painters (`wheelhouse/src/board/paint.rs`) are rewritten to emit a scene in slice G3. Behaviour unchanged |
| #1798 and W1 to W5 (#1809 to #1813) | They edit the board controller and view. Extraction (G3) should follow W1 and W2 or rebase on them; Nano's call (Q1017 item 8). Writes are not part of this note |
| #1799 Markdown editor tab, #1800 Nexus unfreeze | Second consumer and the hardest text test. Not before the Mill Board pilot proves the layer |
| #1707 Portfolio tab, #1705 Let Em Loose tab | Later consumers. They keep painting through the existing pixmap until the layer is proven |
| #1589, #1793 `rusty_vmd` (virtualized markdown) | Possible later consumer; no coupling now |

Nothing is superseded outright. 2381's slices P0 to P6 are replaced by the order below once
Nano approves.

## First cards, in order

Each is one PR; docs and code never share one. Carding follows the priority row, not before.

| Card | Content |
| --- | --- |
| G0 | Throwaway spike: a scene with quads and `rusty_font` glyph atlas drawn by wgpu on native, WebGPU and WebGL. Report wasm size, first paint, repaint, golden match, and CPU-fallback size. Replaces 2381's P0 and answers whether the size budget holds |
| G1 | Create `rusty_render` with the CPU backend (2381's P1, `rusty_pixels` folded in). `rusty_term::gui` re-exports. Native tests unchanged |
| G2 | Scene, flex layout and hit-test, with golden tests. No wgpu |
| G3 | `rusty_board_ui`: Mill Board `view()` returns a tree; Wheelhouse keeps its host (2381's P2) |
| G4 | `rusty_render_wgpu` behind a feature in Wheelhouse: the Mill Board tab on wgpu, CPU fallback kept |
| G5 | `rusty_board_web`: the same tab in a browser against a local board (2381's P3), fallback ladder |
| G6 | Parity with S3 to S5, then the accessibility mirror (2381's P4 and P5) |
| G7 | Review for Nano: keep, widen to the Markdown editor, or stop |

## Questions for Nano (Q1017), approved as recommended in D1125

1. **Direction:** wgpu as target with CPU and canvas 2D as fallback, amending 2381? (recommended: yes)
2. **Names:** `rusty_render` and `rusty_render_wgpu`, with `rusty_pixels` folded in?
3. **wgpu version** newer than 22 for wasm (lockfile change, rusty_term D23 and rusty_term D302)?
4. **Web glue:** may the web host use `wasm-bindgen` and `web-sys`, against the rusty_term D440 precedent?
5. **Layout:** first-party flex subset, not `taffy`? (recommended: first-party)
6. **Text:** `rusty_font` only now, a shaper only on a measured need?
7. **`rusty_gpu` and `rusty_gui`:** leave out of scope?
8. **Order:** extract after W1 and W2, or before?

The design expert (`rusty-term-expert`) found no recorded decision that conflicts with a
GPUI-style tree, layout, atlas or frame scheduler. It flagged items 3 to 5 as gated by rusty_term D23, and
asked whether the whole direction changes 2381's recommendation; Nano's message above is the
answer to that. GUI look and feel questions go to `rusty-term-design-expert`.

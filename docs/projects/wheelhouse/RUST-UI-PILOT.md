# Wheelhouse: one Rust UI for Mill Board, native and WASM (design note, card #1802)

Design only. No code, no new crate, no dependency, until each gate below is passed. Facts
were read from the repo on 2026-12-14 and 2026-12-15. This is the one canonical note for the
pilot's renderer and slices; PR 2392 holds an earlier, separate draft of the render layer and
is left as it is.

## Status: what is confirmed and what is proposed

| Item | Status |
| --- | --- |
| Renderer direction: wgpu is the target for native and WASM; the CPU pixmap path (native) and canvas 2D (browser) are the fallbacks | **Confirmed** by Nano on 2026-12-15 (the PR 2381 comment of that date; item 1 of the row below). Replaces this note's first Canvas-2D-first recommendation (Q1016, D1116) |
| Reconciling this note into one ordered proposal | **Confirmed** (same comment) |
| The eight render-layer items of Q1017 (D1125): wgpu target, names `rusty_render` and `rusty_render_wgpu` with `rusty_pixels` folded in, a wgpu above 22 for wasm, `wasm-bindgen` and `web-sys` in the web host, first-party flex layout, `rusty_font` only for text, `rusty_gpu` and `rusty_gui` out of scope, extraction order | **Approved as design direction** by Nano: "8 x I Approve" (project thread cmsg_01Kb6QkF4682cDRBLBgAVcwZPaPtkTM6HuuCWjxSSR1d8S, 2026-12-14) and "All 8 were approved" (cmsg_01Kb6QkF4682cDRBLBgAVcwZAbFtQ2cT4qdSuMyfKFPQU2, 2026-12-15). The record is in remind-me, not in the checked-in decision pack |
| Each crate creation, each dependency or lockfile change, phase execution and carding of G0 to G7 | **Still separately gated**: its own card and PR (rusty_term D23, D302, D440). Wheelhouse is High in PRIORITIES.md (D1118), which authorises no card by itself |
| Replacing `ui.html` | **Proposed** as a later decision; the pilot does not replace it |
| Unchanged and still standing from D1116: serve the wasm files from a directory (Q1015), read-only pilot, `ui.html` kept | Standing |

## Summary

Write the Mill Board front end once in Rust. Wheelhouse's Mill Board tab is already a pure
controller and view model (`crates/apps/wheelhouse/src/board`) that paints into a CPU `Pixmap`.
The pilot keeps that controller, has the painter emit a scene of typed primitives, draws the
scene with wgpu (Vulkan, DX12 and Metal natively; WebGPU, then WebGL2, in the browser), and falls
back to the CPU backend when there is no GPU path. The browser build reaches the board through its
own `POST /api/<op>`. It is read-only and the existing web UI stays.

## What exists (read from the repo)

| Fact | Where |
| --- | --- |
| App-tab pixel layer: `Pixmap`, `Rect`, icons, `UiText` (two embedded Instrument Sans files, 137 KB, rasterised by `rusty_font`), widgets, `Chrome` (colours from `rusty_term_core::Theme`). In `rusty_term::gui`, behind the `gui` feature (winit, softbuffer, accesskit) | `crates/libs/ui/rusty_term/src/gui/{paint,text,widgets,chrome}.rs` |
| Tabs paint CPU pixmaps (`0xRRGGBB` `u32`); the window blits them. wgpu 22 (optional `gui-gpu`) draws only the terminal cell renderer: glyph atlas and instanced quads | `ExternalTab::painted`, `gui/gpu.rs` |
| Mill Board tab: closed `Read` enum, pure parsers (`view.rs`), pure controller (`tab.rs`, returns the next `Read`, no I/O), `paint.rs`; `host.rs` runs reads on a worker thread through `rusty_mill_board --call`. The GUI never holds the token (Nano, 2026-11-30) | `crates/apps/wheelhouse/src/board/` |
| Web UI: one `ui.html` (2,023 lines) embedded in the board binary, served at `/` and `/inbox`; `POST /api/<op>` with a Bearer token kept in `localStorage`; same origin, no CORS | `rusty_mill_board/src/{ui.html,web.rs}` |
| Board server: `Host` check; shared token, per-agent tokens or OAuth (server side only); role and project scope per credential | `web.rs` |
| Precedent: `rusty_mux_web`, a wasm `cdylib` with plain `extern "C"` exports, no `wasm-bindgen` (C15, rusty_term D440, D441, D680) | `docs/projects/mux/C15-WEB-CLIENT.md` |
| `rusty_font`, `rusty_json` and `rusty_term_core` pass `cargo check --target wasm32-unknown-unknown` (run 2026-12-14) | session |
| `text.rs` imports `Glyph` and `rasterize_id` from `gui/font.rs`, which holds terminal-cell code (`Shaper`, `config`, `png_decode`). Only a `rusty_font`-based glyph rasteriser can move | `gui/{text,font}.rs`; `rusty-term-expert` |

## 1. Architecture: controller and scene stay pure; backends and hosts are adapters

Three phases, as in a GPUI-style layer: the controller's model becomes a **tree** (`view(&Model)
-> Tree`, pure and golden-testable without a GPU), layout and paint turn the tree into a
**scene** (quads, glyph runs, images; paths and shadows only when a view needs them), and a
**backend** presents the scene. Frames are scheduled on demand (a dirty flag and one
request-frame call; `requestAnimationFrame` only while dirty), not by a fixed loop. Input,
hit-testing and one focus owner per tab come from the tree; the tab seam from #1705 stays.

Not taken from GPUI: copied code (ideas only; check any licence before pasting a snippet), an
entity map, subscriptions, an async executor or a 120 fps loop (no abstraction before two call
sites; state stays owned by the tab), and a native-only platform layer (the platform edge is a
port: winit and softbuffer today, a JS shim in the browser). Glyphs are rasterised with
`rusty_font` on every target, so native and web pixels are comparable; layout is a small
first-party flex subset (row, column, gap, grow, padding) rather than `taffy`, because a layout
crate is a new dependency (D23).

## 2. Crate split (names approved as design direction; each crate still needs its own card)

Justified now because the browser is a second real caller of the pixel layer.

| Crate | Layer | Holds | Depends on |
| --- | --- | --- | --- |
| `rusty_render` | libs/ui | Scene, tree, flex layout, hit-test and focus, theme tokens, text interface, frame scheduling, and the **CPU backend**: `Pixmap`, `Rect`, icons, `UiText` and its fonts, widgets, `Chrome` (what an earlier draft of this note called `rusty_pixels`). No I/O, no wgpu | `rusty_font`, `rusty_term_core` (theme only; to be reconsidered) |
| `rusty_render_wgpu` | libs/ui | wgpu backend: WGSL pipelines (quad, glyph, image), glyph atlas, instanced draws, surface and device-loss handling | `rusty_render`, `wgpu` |
| `rusty_board_ui` | libs/ui | The tab's `Read` enum, parsers, controller, `view()`, moved from `wheelhouse/src/board` | `rusty_render`, `rusty_json` |
| `rusty_board_web` | apps (`cdylib`) | Browser host: canvas, input, `fetch`, accessibility mirror, and `www/` | `rusty_board_ui`, `rusty_render_wgpu` |

Wheelhouse keeps only `host.rs` (child process, threads). `rusty_term::gui` re-exports the moved
types, so nothing downstream changes. Splitting wgpu out keeps the core cheap to check for
`wasm32` and lets the CPU path ship as a small bundle. `rusty-term-expert` found no recorded
decision against moving the pixel layer; the move takes only a `rusty_font`-based glyph rasteriser
(about 100 lines, to be confirmed), not `font.rs` or `shape.rs`.

Out of scope and unchanged: terminal cells stay on the cell grid and `gui/gpu.rs` (Nano,
2026-12-07). The repo's `rusty_gpu` and `rusty_gui` (sovereign `no_std` CPU rasteriser and
windowing; optional dependencies of `rusty_term`, so not callerless) are neither used nor replaced.

## 3. wgpu and the WASM path

- **Native:** wgpu 22 is already in the repo for the terminal. A tab can use the same device.
  No new dependency for native.
- **Web:** wgpu on `wasm32` uses WebGPU where present, else WebGL2. A wgpu newer than 22 and
  wasm glue (`wasm-bindgen`, `web-sys`, against the D440 plain-`extern "C"` precedent) are likely
  needed. Both are approved as direction (Q1017 items 3 and 4); the lockfile change itself is
  gated to its own card and PR.
- **Fallback ladder:** WebGPU, then WebGL2, then the CPU backend presented with canvas 2D
  `putImageData`. Native: wgpu, then the existing softbuffer CPU path. The ladder is also the
  answer if wgpu's wasm build is too large.
- **Shaders:** WGSL written by us, a handful of pipelines.
- **Measurement and fallback criteria (spike G0):** wasm size of each rung, first paint at
  1440x900 and 2x scale, repaint time for a scroll, and a size budget agreed with Nano. The CPU
  path is kept if the wgpu bundle misses the budget or a rung is unavailable. Parity: a golden
  image of one fixed board reply from the CPU backend, bit-exact on native and wasm, and from
  the wgpu backend within a tolerance on native and web.

## 4. How the browser reaches the board, and authenticates

**Serve the wasm build from the board itself**, beside the existing page (for example
`/ui/rust/`): same origin, the same `POST /api/<op>`, the same `Host` check, no CORS and no
change to the API's shape. Hosting elsewhere would force CORS onto the board, which is an API
change; not recommended.

- The page gets a token the way `ui.html` does today: URL fragment or a pasted token, kept in
  `localStorage`. The board's OAuth support is server side only (endpoints, bearer validation);
  `ui.html` has no OAuth client. A browser OAuth flow (client registration, redirect, PKCE,
  token lifecycle in the JS host) is real work and **deferred** out of the pilot.
- **The wasm module never holds the token.** The JS shim attaches the `Authorization` header to
  each request, which keeps Wheelhouse's rule in the browser too.
- The board decides what each credential sees. The pilot's `Read` enum is closed and read-only,
  so it cannot ask for a write. Writes belong to #1798 and go through the same `/api/<op>` and
  gates; this note adds none.
- The wasm files reach the board as a served directory built in CI, not an embedded committed
  binary (D1116, Q1015): no build-order coupling and a small board change.

## 5. The current web UI

Unchanged by the pilot. `ui.html` keeps `/` and `/inbox` and stays the only UI with writes,
settings, the roadmap and the decision inbox. Replacing it would be proposed later as its own
decision, after write parity (#1798), the accessibility mirror shipping, and a week of use.
Deleting `ui.html` is out of scope.

## 6. Risks and trade-offs

| Risk or cost | Mitigation | Remaining cost |
| --- | --- | --- |
| No native text selection, find-in-page or screen reader on a canvas | A visually hidden DOM mirror generated from the tree (the tree is data); native feeds the tree to `accesskit` | Mouse selection stays absent; the mirror is its own slice |
| **Text rendering:** `rusty_font` rasterises glyphs; shaping (ligatures, bidi, complex scripts), subpixel positioning, fallback fonts and atlas eviction are unproven | Latin only in the pilot, stated; a text interface so a shaper can slot in; a shaper (cosmic-text, swash) is a dependency question on a measured need. The Markdown editor tab (#1799) is the real test | Not general text |
| First-load size: wgpu's wasm build, shader path, fonts (137 KB) | Measure in G0; budget with Nano; compress; lazy-load the wgpu backend; CPU backend loads first | Always heavier than `ui.html` |
| WebGPU availability, WebGL2 limits | The fallback ladder; test each rung in CI where possible | Three code paths |
| Scope creep into a general toolkit | Pilot surface only: lists, text, bars, buttons, scrolling; anything else needs a second real caller | Discipline |
| Two renderers drifting | One scene, shared golden tests, one theme source | Tolerance on GPU output |
| Input: IME, touch, clipboard, high-DPI on web | Deferred and listed as a known gap | Not DOM parity |
| Two UIs in step | The pilot is read-only and short lived by design | Until the decision in section 5 |

No embedded webview (wry): out of scope.

## 7. Slices (proposed, ordered, each separately gated and carded)

Each is one PR; docs and code never share one. None starts before its gate. They replace the
earlier P0 to P6 list and keep the same intent.

| Slice | Content |
| --- | --- |
| G0 | Throwaway spike: a scene with quads and a `rusty_font` glyph atlas drawn by wgpu on native, WebGPU and WebGL; report sizes, first paint, repaint, golden match, and the CPU fallback's size. Settles section 3 |
| G1 | Extract `rusty_render` with the CPU backend; `rusty_term::gui` re-exports; native tests unchanged |
| G2 | Scene, flex layout and hit-test with golden tests; no wgpu |
| G3 | `rusty_board_ui`: `view()` returns a tree; Wheelhouse keeps `host.rs`. Follows or rebases on the write cards W1 and W2 (#1809, #1810), which also edit the board controller |
| G4 | `rusty_render_wgpu` behind a feature in Wheelhouse: the Mill Board tab on wgpu, CPU fallback kept |
| G5 | `rusty_board_web`: columns for one project in a browser against a local board; token in the shim; the board serves the files; fallback ladder |
| G6 | S3 to S5 parity in the browser, then the accessibility mirror and find-in-page |
| G7 | Review for Nano: keep, widen (Markdown editor tab #1799), fold into the web UI plan with #1798, or stop |

Other tabs (#1707 Portfolio, #1705 Let Em Loose) keep painting through the existing pixmap
until the layer is proven; the terminal stays on cells.

## 8. Open items for Nano

Logged in remind-me; cite them, do not restate. Answers to Q1015 and Q1016 are D1116 (Q1016
superseded as above). The eight render-layer items are Q1017 and D1125, approved as design
direction (status table). Still to settle, each at its own gate: every crate creation and
dependency change when its card is opened, the extraction order against W1 and W2 (G3), the size
budget from G0, and carding.

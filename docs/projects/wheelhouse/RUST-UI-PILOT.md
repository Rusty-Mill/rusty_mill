# Wheelhouse: one Rust UI for Mill Board, native and WASM (design note, card #1802)

Design only. No code, no new crate, until Nano approves this note. Facts below were read
from the repo on 2026-12-14. Status of every decision here: **Proposed**.

## Summary

Write the Mill Board front end once in Rust. Wheelhouse already does: the Mill Board tab is a
pure controller and view model (`crates/apps/wheelhouse/src/board`) that draws into a CPU
`Pixmap`. The pilot compiles that same code to WASM, blits the pixmap to a canvas, and sends
the controller's reads to the board's own HTTP API.

Two recommendations differ from the card's wording:

1. **No wgpu for the UI.** The app tabs are CPU pixmaps today, not GPU draws. Present the
   same pixmap with canvas 2D `putImageData` (the route D441 already took for the mux web
   client). wgpu stays an option, not a dependency.
2. **The web UI is not replaced by the pilot.** The pilot is read-only (S1 to S5); `ui.html`
   is the only UI that writes. Replacement is a later decision, gated on write parity (#1798).

## What exists (read from the repo)

| Fact | Where |
| --- | --- |
| App-tab pixel layer: `Pixmap`, `Rect`, icons, `UiText` (two embedded Instrument Sans files, 137 KB, rasterised by `rusty_font`), widgets, `Chrome` (colours from `rusty_term_core::Theme`). Lives in `rusty_term::gui`, behind the `gui` feature (winit, softbuffer, accesskit). | `crates/libs/ui/rusty_term/src/gui/{paint,text,widgets,chrome}.rs` |
| Tabs paint CPU pixmaps (`0xRRGGBB` `u32`); the window blits them. wgpu 22 is used only by the terminal cell renderer (`gui-gpu`). | `ExternalTab::painted`, `gui/gpu.rs` |
| Mill Board tab: closed `Read` enum, pure parsers (`view.rs`), pure controller (`tab.rs`, returns the next `Read`, does no I/O), `paint.rs`; `host.rs` runs reads on a worker thread through `rusty_mill_board --call`. The GUI never holds the token (Nano, 2026-11-30). | `crates/apps/wheelhouse/src/board/` |
| Web UI: one `ui.html` (2,023 lines) embedded in the board binary, served at `/` and `/inbox`; calls `POST /api/<op>` with a Bearer token it keeps in `localStorage`; same origin, no CORS. | `rusty_mill_board/src/{ui.html,web.rs}` |
| Board server checks `Host`, takes a shared token, per-agent tokens or OAuth, and applies role and project scope per credential. | `web.rs` |
| Precedent: `rusty_mux_web`, a wasm `cdylib` with plain `extern "C"` exports, no `wasm-bindgen`, plus a small `www` page (C15, D440, D441, D680). | `docs/projects/mux/C15-WEB-CLIENT.md` |
| `rusty_font`, `rusty_json` and `rusty_term_core` pass `cargo check --target wasm32-unknown-unknown` (run 2026-12-14). | this session |

## 1. Crate split

Justified now because the browser is a second real caller of the pixel layer (no
abstraction before two call sites). Three new crates; each is a new name, so each needs
Nano's approval and stays Proposed until he accepts it on the PR (D37).

| Crate | Layer | Holds | Depends on |
| --- | --- | --- | --- |
| `rusty_pixels` | libs/ui | `Pixmap`, `Rect`, icons, `UiText` and its fonts, widgets, `Chrome`, and the small glyph rasteriser `UiText` needs | `rusty_font`, `rusty_term_core`. No winit, no I/O. |
| `rusty_board_ui` | libs/ui | The tab's `Read` enum, parsers, controller, painting, moved unchanged from `wheelhouse/src/board` | `rusty_pixels`, `rusty_json` |
| `rusty_board_web` | apps (`cdylib`) | `extern "C"` exports, the wasm host, and `www/` (a small page and JS for canvas, input, `fetch`) | `rusty_board_ui` |

Wheelhouse keeps only `host.rs` (child process, threads) and depends on `rusty_board_ui`.
`rusty_term::gui` re-exports the moved types, so nothing downstream changes. This follows
ports and adapters: the controller already returns an opaque read and takes the reply, so a
host is a thin adapter. Native runs it through the client process; the browser runs it
through `fetch`.

Checked with `rusty-term-expert`: no D-number forbids moving the pixel layer, and it adds no
third-party dependency (D23). One real obstacle: `text.rs` imports `Glyph` and
`rasterize_id` from `gui/font.rs`, which is terminal-cell code (`Shaper`, `config`,
`png_decode`). The move must take only a rusty_font-based `Glyph` and `rasterize_id`
(about 100 lines to be confirmed in P1), not `font.rs` or `shape.rs`.

## 2. wgpu and the WASM path

The card asks whether the renderer can sit on wgpu for both targets. It can, but the board UI
does not need it: lists, text and bars repaint on events, not per frame. Reasons not to:

- The UI renderer is already a CPU rasteriser and works; wgpu would be a second renderer
  for it, with a GPU text path to build.
- wgpu in a wasm build is a large dependency (WebGPU/WebGL back ends, shader compiler),
  against the repo's minimal-dependency rule (D23, D302).
- Canvas 2D `putImageData` with a damaged rectangle needs no new dependency and matches
  D441 ("WebGL only if a measured need appears").

The pilot measures, in P0: wasm size, first paint time at 1440x900 and 2x scale, repaint time
for a scroll. If a measured need appears, the one change is the present step (upload the
pixmap as a texture); the controller and painting do not move. Also noted, not used: the
repo's `rusty_gpu` and `rusty_gui` crates (sovereign `no_std` presenter and windowing) have
no callers in `rusty_term` today; they are outside this pilot.

Risk to test in P0: native and wasm must paint the same pixels. A golden pixmap hash of one
fixed board reply, taken on both targets, proves it (f32 and SIMD paths in `rusty_font`).

## 3. How the browser reaches the board, and authenticates

**Serve the wasm build from the board itself**, beside the existing page (for example
`/ui/rust/`). Then it is same origin: the same `POST /api/<op>` path, the same `Host`
check, no CORS, no change to the API's shape. Hosting it elsewhere would force CORS onto
the board, which is an API change; not recommended.

Authentication reuses what the web UI does:

- The page gets a token the way `ui.html` does today: URL fragment, or a pasted token, kept
  in `localStorage`. The board's OAuth support (`with_oauth`) is the server side only
  (endpoints, bearer validation); `ui.html` has no OAuth client. A browser OAuth flow
  (client registration, redirect, PKCE, token lifecycle in the JS host) is real work and
  **deferred**: out of the pilot.
- **The wasm module never holds the token.** The JS shim attaches the `Authorization`
  header to each request. This keeps Wheelhouse's rule (the UI code never holds the token)
  in the browser too, and a bug in the Rust UI cannot leak it.
- The board decides what each credential sees, exactly as now. The pilot's `Read` enum is
  closed and read-only, so it cannot ask for a write. Writes belong to #1798 and go through
  the same `/api/<op>` and gates; this note adds none.

Open: how the wasm bytes reach the board binary. `ui.html` is `include_str!`; a wasm file
built from another crate makes the board's build depend on a wasm build. Options: the board
serves a directory given by a flag and CI builds the wasm (recommended: no build-order
coupling, and it is a small board change), or the board embeds a committed binary (rejected:
build artefacts in the repo). Q1015.

## 4. The current web UI

Unchanged by the pilot. `ui.html` keeps `/` and `/inbox`, and stays the only UI with writes,
settings, the roadmap and the decision inbox. The pilot lives at its own path. Only after
all of these hold would a replacement be proposed, as a separate decision for Nano: write
parity (#1798), the accessibility mitigation below shipped, and a week of use. Deleting
`ui.html` is out of scope.

## 5. Trade-offs to accept

| Cost | Mitigation proposed | Remaining cost |
| --- | --- | --- |
| No native text selection, find-in-page or screen reader on a canvas | Because the view model is pure, emit a visually hidden DOM mirror of it (list, buttons, headings) from the same data; native Wheelhouse already has accesskit | Selection by mouse still absent; a mirror is extra work (own slice, P5) |
| Heavier first load | Measure in P0; ship compressed; the fonts are 137 KB of it | Always more than `ui.html` |
| Clipboard, IME, touch, high-DPI | Shim handles scale and copy of a card number; IME and touch deferred | Not parity with a DOM page |
| Two UIs to keep in step | The pilot is read-only and short lived by design | Until the decision in section 4 |

No embedded webview (wry): out of scope, as the card says.

## 6. Slices

Each slice is one PR; docs and code never share one. Each new crate waits for Nano's name
approval. None starts before he approves this note.

| Slice | Content |
| --- | --- |
| P0 | Spike, thrown away: compile `rusty_term::gui`'s pixel layer plus the Mill Board view to wasm, report size, timings, golden-hash match. Settles section 2. |
| P1 | Extract `rusty_pixels`; `rusty_term::gui` re-exports; native tests unchanged and green. |
| P2 | Extract `rusty_board_ui` from `wheelhouse/src/board`; Wheelhouse keeps `host.rs`. No behaviour change. |
| P3 | `rusty_board_web`: columns for one project in a browser against a local board, token in the shim, board serves the files (Q-RU1). |
| P4 | S3 to S5 parity in the browser: needs-Nano and progress, polling by `board_events`, card detail. |
| P5 | Accessibility mirror and find-in-page. |
| P6 | Review for Nano: keep, fold into the web UI plan with #1798, or stop. |

## Questions for Nano

1. **Approve this note, and the three crate names `rusty_pixels`, `rusty_board_ui`,
   `rusty_board_web`?** Recommended: yes. Alternative: different names, or only P0 first.
2. **Q1015: how does the board get the wasm files?** a) it serves a directory named by a
   flag, CI builds the wasm (recommended); b) embeds a committed binary.
3. **Q1016: canvas 2D now, wgpu only on a measured need?** a) yes (recommended); b) build
   the wgpu present step in the pilot regardless.

Q1015 and Q1016 are logged in remind-me (non-blocking, defaults as recommended). Answers are
logged there too, and this note then cites the numbers.

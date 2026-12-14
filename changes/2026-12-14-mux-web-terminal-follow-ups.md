---
category: Added
changelog: The mux web client now follows the program's terminal modes and has resize, mouse reporting, bracketed paste, application cursor keys and scrollback (C15 follow-ups, card #284).
---
## 2026-12-14 - Mux web client: resize, mouse, bracketed paste, cursor keys, scrollback

- **Added:** `rusty_mux_web` reads the program's modes (`mux_modes`) and the page uses them: cursor keys and Home/End are `ESC O x` under DECCKM, paste is wrapped in `ESC[200~`/`ESC[201~` under `?2004` (an embedded end marker is removed), and presses, drags, hover and the wheel are reported under `?1000`/`?1002`/`?1003` (SGR under `?1006`, legacy bytes otherwise; Shift keeps the mouse for the page; a press the page loses to blur or a replaced connection is released or dropped, never left held). A window resize asks the server to resize the block, but only while the page already holds the lease, and the screen follows the server's `BlockResized` event. The wheel and Shift+PageUp/PageDown/Home/End scroll the history locally, typing returns to the live screen. D1102, D1103, D1104, D1106.
- **Added:** `web/tests/input.mjs` checks the page in Chromium against a mock server that plays recorded streams (`web/tests/fixtures/`, kept current by a native test); `rusty_mux_server/tests/web_view.rs` checks resize against a real server. `input.mjs` runs in the `rusty-mux-web-wasm` CI job.
- **Known limitations:** no `?1005`/`?1015`/`?1016` mouse encodings, no `?1007` wheel-to-arrows on the alternate screen, no selection or copy, no scrollbar. The blue on the dark page is still open with the design expert.

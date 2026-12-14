# Web client (C15): plan

Status: W1-W5 built; C15 done, C16 partial (W5 evidence is Linux-only and uses the test client). Card #284 (C15/C16). Decisions D440 to D442 and D443 (the browser-auth correction)
and Q113 are in the rusty_term handoff pack (`[default]`, Proposed); D444 to D449 and Q114 to Q119 are reserved
for this plan's later rows.

## Where it stands

C16's native part is done (`rusty-mux-gui`), the TUI exists. What is left is a browser client that attaches over
C56's WebSocket (card #685, an owner gate of its own) and passes the Phase 4 convergence test against the TUI and GUI.
`crates/libs/ui/rusty_term/web` ("Nebula") is a PTY-bridge prototype, not a mux client; it stays one.

## Shape

| Part | Choice | Why |
|---|---|---|
| Decoder | `rusty_mux_proto --features screen` and `rusty_term_core` compiled to `wasm32-unknown-unknown` (D440) | One source of truth with `message.rs`. Both build for wasm today with no change (`cargo check -p rusty_mux_proto --features screen --target wasm32-unknown-unknown`). |
| Glue | Plain `extern "C"` exports in a thin `cdylib` crate, no `wasm-bindgen` (D23) | Third-party dependency avoided. Needs `unsafe`, so it is its own crate: a new name, Nano's approval. |
| Renderer | Canvas 2D cell grid painted from checkpoint cells; WebGL only on a measured need (D441) | xterm.js would need synthesized VT and a second parser beside `rusty_term_core` (D11). Look and layout go to `rusty-term-design-expert` (D10). |
| Transport | C56 WebSocket, off by default | Not built here. Browser authentication and admission are C56's contract (D540, built): the token is the first 32 bytes of the stream and the allowlist names `token:NAME`. It was to settle before W2: a WebSocket has no OS socket credentials, so the server's `peer_check` cannot supply them; the remote TLS path (`server/src/tls.rs::serve_peer`) verifies a token and checks the allowlist before `conn::run`, which is the model to follow. C25 then represents the identity that check verified; it does not authenticate. |
| Input | Committed IME text as `Input` bytes; key names per C32 | Slice 1 has no predictive echo (needs the echo ack, PREDICTIVE-ECHO.md). |
| Resume | D44 grace and token, D46 lease re-ask, D83 grant survives grace, D120 `RequestLease` (D442) | The web client has no rules of its own. |

## Slices (child cards after the plan merges, parent #284)

1. W1 wasm glue crate: decode a checkpoint and delta, expose a cell buffer; native round-trip tests on the same bytes.
2. W2 attach and render: connect, draw, resync, over C56.
3. W3 input and lease: keys, IME, lease ask and re-ask.
4. W4 reconnect and convergence test against TUI and GUI.

W1 can start before C56; W2 onwards waits on #685. W1 is built as `rusty_mux_web` (D680, D681); W2 is built (D683, D682): the page is `crates/apps/rusty_mux/crates/web/www`, served beside `rusty_mux_web.wasm`; a guest must be shared the session first (C14). W3 types through the lease (D684); a guest needs a full `GrantLease`. W4 is built (D685): reconnect inside D44's grace with the client token, and `rusty_mux_server/tests/web_view.rs` for convergence; the keyboard-focus and reconnect browser checks run in CI (`rusty-mux-web-wasm`) with Playwright 1.63.0 as a pinned dev dependency (Nano approved, 2026-12-09). W5 runs the page in Chromium against a real `--wss` server beside a native client (`rusty_mux_server/tests/web_browser.rs`, driving `web/tests/convergence.mjs`; `cargo test ... --test web_browser -- --ignored`, in the same CI job) and checks the same screen at attach, after output and after a dropped socket. The native client stands for the TUI and GUI (one wire path, one engine); no TUI or GUI process is in that loop.

## Needs Nano (Q113, non-blocking until the build)

The start of the C15 build row (D37, D190); the glue crate's name; a CI `wasm32` step (target install); any npm
dependency or lockfile change for the web assets. C56's own gate stays on card #685.

## Follow-ups (card #284, 2026-12-14)

Nano asked for the five W5 leftovers on 2026-12-14. Built: application cursor keys and bracketed paste (D1102), window resize (D1103), mouse reporting (D1104) and scrollback (D1106). `web/tests/input.mjs` plays recorded server streams (`web/tests/fixtures/`) to the page in Chromium. Still open: `?1005`/`?1015`/`?1016` mouse encodings, `?1007` wheel-to-arrows, selection and copy, and the ANSI blue contrast on the dark page (design expert).

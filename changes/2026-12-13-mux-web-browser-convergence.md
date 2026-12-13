---
category: Added
changelog: The mux web client is now tested in a real Chromium against a real `--wss` server beside a native client (C15 W5, card #284).
---
## 2026-12-13 - Mux web client: real-browser convergence test

- **Added:** `rusty_mux_server/tests/web_browser.rs` drives the page (`web/tests/convergence.mjs`) in Chromium against a real server and checks it shows the native client's screen at attach, after output and after a dropped socket; a token guest is refused until the owner shares the session. Runs in the `rusty-mux-web-wasm` CI job. The TLS and WebSocket test server moved to `tests/common/wss.rs`, shared with `ws.rs`.
- **Known limitations:** the native client stands for the TUI and GUI; no TUI or GUI process is in the loop. Resize, mouse, bracketed paste and scrollback are not built.

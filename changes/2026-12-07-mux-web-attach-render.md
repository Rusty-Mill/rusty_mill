---
category: Added
changelog: The web client attaches to a block over --wss and draws its screen (C15 W2, view only).
---
## 2026-12-07 - Web client attach and render (C15 W2)

- **Added:** `rusty_mux_web` runs the attach (Hello, Welcome, Attach, retry after a refusal) and the page in `crates/apps/rusty_mux/crates/web/www` connects over C56's `wss://`, sends the token, attaches to a block and paints its screen on a canvas. Checked in Chromium against a real server.
- **Known limitations:** view only (no input, lease, resize, scrollback, reconnect or IME: W3, W4). A token guest sees a session only after its owner shares it with the guest's client id (C14). The look is a default, not yet reviewed by design.

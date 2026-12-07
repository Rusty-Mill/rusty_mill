---
category: Added
changelog: The web client types into its block: keys, IME text and paste go through the input lease (C15 W3).
---
## 2026-12-07 - Web client input and lease (C15 W3)

- **Added:** `rusty_mux_web` asks for the input lease on the first typing and sends the bytes once it is held; the page turns keys, IME text and paste into bytes. A refusal or a lease taken by another client is shown and the next typing asks again. Checked in Chromium against a real server.
- **Known limitations:** a token guest needs a full lease grant from the owner. No resize, application cursor keys, bracketed paste, mouse or reconnect yet (W4).

---
category: Added
changelog: rusty-mux-server --wss serves the mux protocol over WebSocket (wss://) with the TLS listener's token and allowlist (C56).
---
## 2026-12-07 - C56 WebSocket transport for the mux API

- **Added:** `rusty-mux-server --shared ALLOW --tls ... --wss ADDR:PORT` opens a second port whose peers speak WebSocket over TLS. The first binary message carries the 32-byte token, then the same protocol a socket carries; admission is the TLS listener's (token file plus `token:NAME` on the allowlist). Off by default, no plain `ws://`, no new wire bit, no third-party crate (in-workspace `rusty_sha1` for the accept key). Frames must be masked and at most 1 MiB; text frames are refused.
- **Known limitations:** Linux only, like the TLS listener. No permessage-deflate. The web client (C15 W2) is not built here.

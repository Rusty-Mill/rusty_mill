---
category: Added
changelog: The rusty_mux server keeps a bounded ring of recent API calls that `rusty-mux-ctl api history` shows (C67).
---
## 2026-12-07 - API call history (C67, card #696)

- **Added:** `api-history` (request type 0x39, `Features::API_HISTORY`, bit 1 of the second features word, rusty_term D570) and `rusty-mux-ctl api history`. One line per call: time, caller principal, request kind, result, microseconds. `rusty-mux-server --api-history N` sizes the ring (256; 0 keeps none).
- **Known limitations:** wire is Proposed until Nano's review (D27). Never stores a body or argument; typing, resizes, syncs and forward frames are not recorded. The ring is in memory only and the server's own account alone reads it.

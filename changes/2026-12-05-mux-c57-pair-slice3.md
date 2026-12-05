---
category: Added
changelog: "The terminal client can make a pairing QR code itself: prefix P opens a pair overlay (C57 slice 3)."
---
## 2026-12-05 - C57 pairing, slice 3: TUI QR display

- **Added:** `rusty-mux` action `pair` (prefix `P`, `rusty-mux-ctl client run pair`): an overlay asks for the principal (`ts:LOGIN` or `ts-node:NAME`), shows what admitting it grants, and on `y` runs `rusty-mux-ctl pair ... --yes` on this host and draws the QR code and link. A pane too small for the whole code says so rather than draw a cut one. Closing the overlay drops the token. Set `RUSTY_MUX_PAIR_FILE` (the server's pairing file) and `RUSTY_MUX_PAIR_ADDRESS` (its tailnet `HOST:PORT`); `RUSTY_MUX_PAIR_FINGERPRINT` and `RUSTY_MUX_CTL` are optional.
- **Known limitations:** Local servers only: it edits the pairing file on this host, so a client attached over SSH has nothing to set and the overlay says what to set. No new wire message and no new dependency. The GUI display waits for C59.

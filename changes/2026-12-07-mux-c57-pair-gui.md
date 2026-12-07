---
category: Added
changelog: "The GUI's command palette can pair a device: type its principal, confirm, scan the QR code (C57 slice 4b)."
---
## 2026-12-07 - C57 pairing, slice 4b: GUI QR

- **Added:** "Pair a device" in the GUI's command palette (shown only when `RUSTY_MUX_PAIR_FILE` and `RUSTY_MUX_PAIR_ADDRESS` are set, as for the TUI; `RUSTY_MUX_PAIR_SSH` pairs a server on another host, slice 5). It asks for `ts:LOGIN` or `ts-node:NAME`, shows what admitting it grants, and on `Y` makes a 5 minute, one-use token with `rusty-mux-ctl pair` and paints its QR code dark on a light square in both themes. Esc drops the code. `rusty_term`'s `Source` gains `pairs`, `pair_consent` and `pair`, default off.
- **Known limitations:** The link for a device with no camera is not shown (use `rusty-mux-ctl pair`). The expiry reads as unix seconds, as on the TUI. QR placement and colours are the interim of pack Q135, not yet a design-expert frame. No wire message, no dependency, no lockfile change. Not checked on a live tailnet (#276).

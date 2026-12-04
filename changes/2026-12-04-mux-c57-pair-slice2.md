---
category: Added
changelog: "rusty-mux-server --pairing FILE admits an unlisted tailnet peer that presents a live pairing token (C57 slice 2)."
---
## 2026-12-04 - C57 pairing, slice 2: server redemption

- **Added:** `rusty-mux-server --shared ALLOW --tailnet ADDR:PORT --pairing FILE` (`Tailnet::pairing` in the library). An unlisted tailnet peer may send a 32-byte pairing token first; the server redeems it durably (under `FILE.lock`: write, sync, rename, directory sync, then admit) and keeps the peer's principal in `FILE`. Paired principals count as listed until revoked; `pair revoke` plus SIGHUP closes their connections. Three bad tokens from one source hold it for 5 minutes. A failed write leaves the state unconfirmed: nothing is redeemed or reloaded until the file and directory sync again.
- **Changed:** `rusty_mux_script::pairing` exports the shared `Lock`, `save` and `sync`; `ctl` uses them. Listed peers and clients are unchanged: no new message, feature bit or stream change.
- **Known limitations:** The ALLOW file is never rewritten. Kill-at-each-step durability is exercised by injected write errors, not by real kills. The client's QR display is slice 3.

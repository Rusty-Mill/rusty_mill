---
category: Added
changelog: Any rusty_mux client can write a frame trace with RUSTY_MUX_TRACE, and `rusty-mux-ctl endpoint` shows which server it reaches (C68).
---
## 2026-12-07 - Developer diagnostics (C68, card #697)

- **Added:** `RUSTY_MUX_TRACE=FILE` makes `rusty-mux-ctl`, the TUI and the GUI append one line per frame (`MICROS > or < KIND BYTES`) to an owner-only file; never a payload. `rusty-mux-ctl endpoint [--json]` shows where the server was chosen from, the socket, a host's addresses and the server's view of the caller.
- **Known limitations:** no wire change. UDP datagram frames are not traced. No GUI panel yet (needs a design look). D576-D578 were allocated from main on 2026-12-07; renumber if another PR took them.

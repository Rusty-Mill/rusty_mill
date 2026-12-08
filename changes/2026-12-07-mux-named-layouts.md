---
category: Added
changelog: rusty-mux-ctl keeps named layouts: `layout save`, `apply`, `list`, `show` (a text diagram) and `delete` (C65).
---
## 2026-12-07 - Named layouts (C65, card #694)

- **Added:** `rusty-mux-ctl layout save NAME [--window ID]`, `apply NAME [--session ID]`, `list`, `show NAME` and `delete NAME`. A layout is kept as its shape (`cols50(_,rows30(_,_))`, no blocks) in `layouts.txt` beside `hosts.json`; `apply` builds it in a new window with the existing `split-block` and `resize-split` requests. `rusty_mux_core::Shape` parses, prints, draws and plans a shape.
- **Known limitations:** no wire change, so applying is several requests and not atomic; only splits and shares are kept (no programs, directories, floats or zoom); every pane starts the server's default shell; if `apply` fails part way it closes the blocks it made, but no request removes a window, so the empty window stays and the error names it. D573-D575 were allocated from main on 2026-12-07; renumber if another PR took them.

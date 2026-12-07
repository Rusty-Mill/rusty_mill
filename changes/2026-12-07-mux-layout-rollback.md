---
category: Changed
changelog: A failed `rusty-mux-ctl layout apply` now removes the window it made, using close-window.
---
## 2026-12-07 - layout apply takes its window back (C65, D580)

- **Changed:** when `layout apply` fails part way, it closes the whole window it made with `close-window` (D580), so no empty window is left. Against a server without `close-window` it closes the blocks as before and the error names the empty window that stays.
- **Known limitations:** apply is still several requests and not atomic. The older-server path is not covered by a test.

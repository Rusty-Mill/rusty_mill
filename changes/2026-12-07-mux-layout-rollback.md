---
category: Changed
changelog: A failed `rusty-mux-ctl layout apply` now removes the window it made, using close-window.
---
## 2026-12-07 - layout apply takes its window back (C65, D595)

- **Changed:** when `layout apply` fails part way, it closes the whole window it made with `close-window` (D595), so no empty window is left. The command still fails with the original error, in its own category; what was taken back is said on a separate stderr line with the window id, and only as far as the server confirmed it. Against a server without `close-window` it closes the blocks and says whether the window is empty or may still hold blocks it could not confirm closed.
- **Known limitations:** apply is still several requests and not atomic. The older-server path is covered by unit tests of the report, not against a live old server.

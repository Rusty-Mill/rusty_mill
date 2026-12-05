---
category: Added
changelog: rusty_term GUI "let em loose" tab reads the live Mill Board inbox through the board client (`[lel] board_url`, `board_client`).
---
## 2026-12-04 - LEL tab board feed

- **Added:** opening the "let em loose" tab reads the Mill Board inbox by running `rusty_mill_board --call inbox_list` on a worker thread (card #1416, slice 3). New optional config section `[lel]`: `board_url` (unset: nothing is spawned and the tab says how to set it) and `board_client` (default `rusty_mill_board` on `PATH`). Failures show the client's last error line; the list stays on screen. The child is killed after 40 s, its reply capped at 4 MiB, and no console window opens on Windows. rusty_term pack D461, D462.
- **Known limitations:** no refresh key, actions or inbox chip yet (later slices). The board token reaches the client through the GUI's environment; the GUI removes it from every other process it starts (auto-started mux server, link opener, notifications, editor), so only the board client gets it (D460).

---
category: Added
changelog: Mill Board can serve the Rust board page's folder under /board/ with the new opt-in --web-dir flag, so the page needs no separate web server.
---

## 2026-12-21 - rusty_mill_board: --web-dir serves the board page (card #1904)

`--web-dir <folder>` (or `MILL_BOARD_WEB_DIR`) makes the board answer `GET /board/` and `GET /board/<file>` from that folder, with `application/wasm` for the wasm modules, which streaming instantiation requires. It is off by default and changes nothing else: `/`, `/inbox`, `/api/*` and `/mcp` behave as before, and the same Host guard applies. A request names one plain file in the folder (letters, digits, `.`, `_`, `-`; no leading dot, no separators) of type html, js, wasm, ttf or txt; symlinks, directories and anything over 16 MiB are refused. Files are read per request, so rebuilding the folder shows at once. The folder is the CI artifact of `rusty_board_web` (card #1834); the page then calls the board's own `/api` with the token in the URL fragment, as before. Q1015.

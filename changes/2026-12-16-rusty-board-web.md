---
category: Added
changelog: New rusty_board_web builds the Mill Board columns for the browser (wasm32, plain C ABI) with a page that owns the canvas, fetch and the token; read-only, CPU canvas rung only.
---
## 2026-12-16 - rusty_board_web: the Mill Board columns in a browser

- **Added:** `rusty_board_web` (Wheelhouse Rust UI pilot slice G5, card #1834, first PR). `Host` wraps the `rusty_board_ui` tab and paints it with the CPU backend into an RGBA buffer; it asks for each read as an operation and JSON arguments and the page answers, so the module holds no token and cannot ask for a write (a card's comment, move and approval keys are not on its key list). `www/` is the page: a canvas, keys, `fetch` of `POST /api/<op>` with the `Authorization` header attached by the page, a token prompt on a 401, and a 5 s check for changes. A wasm smoke test runs the module against a canned board, and a CI job builds it with the new `web` profile, runs the smoke test and uploads the module and page.
- **Known limitations:** The CPU canvas rung only: the WebGPU and lazy WebGL2 rungs wait for approval of the web glue crates. The board does not serve the files yet (a separate board change, behind the board's own queue); until then a same-origin proxy serves them. The module is 379 KB, 172 KB gzipped, over the 150 KB budget (D1141), 73 KB of it the two embedded fonts. No mouse or accessibility mirror yet (G6).

The board's write-drift test read its fixture from the old Wheelhouse path; it now reads it from `rusty_board_ui`, where G3 moved it.

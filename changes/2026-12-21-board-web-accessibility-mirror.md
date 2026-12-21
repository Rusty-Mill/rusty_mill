---
category: Added
changelog: The Mill Board browser page now carries a hidden DOM mirror of the canvas, so screen readers and find-in-page can read the columns, milestones and an open card.
---
## 2026-12-21 - Mill Board web: accessibility mirror (G6)

- **Added:** the wasm host hands the page what is on screen as JSON (`brd_mirror`, `Board.mirror`), and `www/mirror.js` builds a visually hidden DOM from it after each paint: a heading and live status, the columns with counts, Waiting on Nano, milestone progress bars, the cards (current one marked) and an open card's text. Card text is set with `textContent` only. Read-only; the mirror has no handlers.
- **Checked:** the browser already showed the same list, progress strip, polling and card detail as the native tab (it shares `rusty_board_ui::Tab`), so parity needed no code. Verified in Chromium on the CPU rung against a canned board.
- **Known limitations:** the mirror is read-only and does not move focus or selection; the GPU rung's mirror is built the same way but was not run on a real GPU here. An open card still shows the tab's "Enter: write a comment" hint, as the canvas does. Card #1835.

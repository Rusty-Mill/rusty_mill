---
category: Fixed
changelog: In Wheelhouse, the Mill Board and Portfolio tabs no longer run over the status bar, and the board opens on the first column that has cards.
---
## 2026-12-20 - Board and portfolio tabs stop above the status bar

- **Fixed:** the Mill Board and Portfolio pages were sized from the strip down to the window's bottom edge, so they covered the status bar (the "let em loose" page already left 34 px for it). Both now stop above it. The board page does this in Wheelhouse's own host, so the shared `rusty_board_ui` sizing and the web build are unchanged.
- **Changed:** the board opens on the first column that holds a card instead of an empty Backlog. Moving columns, refreshing and re-reading keep where you are; only a project's first read, or a switch of project, picks the column.
- **Known limitations:** the bottom gap is a fixed 34 px (the status bar's height) in each page, as the "let em loose" page has it; it is not read from the window.

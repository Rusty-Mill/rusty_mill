---
category: Added
changelog: Wheelhouse shows a read-only Mill Board tab: columns with card counts and the selected column's cards, for one project at a time.
---
## 2026-12-13 - Wheelhouse Mill Board tab, slice S2

- **Added:** A "mill board" tab beside Let Em Loose. It reads through the board client (no token in the GUI, never the store), shows the board's columns with counts and the selected column's cards (number, title, claim, state, tags), and moves with the arrow keys; P cycles projects and R refreshes. A failed read keeps the last data and says why. Read-only: no key changes the board.
- **Known limitations:** No Needs Nano list, progress strip, card detail or 20 s poll yet (S3 to S5). It reads on open and on R. It uses the `[lel]` board settings until a `[board]` section exists. Not run in a real window.

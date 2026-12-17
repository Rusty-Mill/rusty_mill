---
category: Changed
changelog: The Mill Board tab paints its card rows inside a scroll node instead of slicing them by hand (card #1852).
---
## 2026-12-17 - UI SDK U2: the Mill Board adopts the scroll node

- **Changed:** `rusty_board_ui` builds a window of card rows (one above `skip`, one below the last visible) inside `Node::scroll`, so clipping is the node's job. The controller keeps whole-row `skip`, `scroll()` and `visible()`; the painted output and every fingerprinted golden are unchanged. A fractional offset would scroll by pixels later.
- **Known limitations:** Portfolio still slices its rows by hand (U4); the peek row under the glass strip stays as it is; wasm size delta not measured.

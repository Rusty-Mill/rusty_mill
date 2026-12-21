---
category: Changed
changelog: "wheelhouse: the Board tab now takes the pointer: a click picks a column or a card row and the wheel moves the pick; opening a card stays Enter's (card #1863, D1171)."
---
## 2026-12-21 - Board tab: click and wheel

- **Changed:** `BoardHost` implements `ExternalTab::pointer`. Columns and card rows carry ids in the board view (`paint::Target`); a left click is routed through `Frame::route` on the layout last painted and picks that column or card. The wheel moves the pick by rows (a small turn is one row). A click only picks: it never opens or writes a card. While a card is open, loading, or a comment is being written, the pointer does nothing and the keys keep the tab. Moves and releases are ignored.
- **Added:** `Tab::pick_column`, `Tab::pick_row`, `Tab::wheel`, `paint::Target`, `paint::row_px`.
- **Why:** card #1863; D1171 moved route adoption to the host slice and D1209 approved forwarding the pointer to tabs. Behaviour changes where the pointer now reaches the tab, which D1171 allows.
- **Known limitations:** The click and wheel logic is unit-tested without a window; forwarding from a real window has not been run here. Ids do not change the scene, so the wasm board paints as before; wasm size delta not measured.

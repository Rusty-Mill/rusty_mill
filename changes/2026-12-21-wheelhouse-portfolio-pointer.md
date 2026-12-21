---
category: Changed
changelog: "wheelhouse: the Portfolio tab now takes the pointer: a click on a finding's row selects it and the wheel scrolls the rows (card #1863, D1171)."
---
## 2026-12-21 - Portfolio tab: click and wheel

- **Changed:** `PortfolioHost` implements `ExternalTab::pointer`. Each finding's row is a target in the laid-out frame; a left click is routed through `Frame::route` and selects that finding. The wheel scrolls the list by rows (a small turn is still one row) and, like Up on the first finding, stops following the selection. Moves and releases are ignored. Before, the tab heard keys only, and the window dropped the wheel over it. Nothing here writes to Portfolio Intelligence.
- **Added:** `rusty_term::gui` re-exports `Act`, `Focus`, `Frame`, `Id` and `Input` from `rusty_render`.
- **Why:** card #1863; Nano moved this route adoption to the host slice (D1171) and approved forwarding the pointer to tabs (D1209). The tab's behaviour may change where the pointer now reaches it, which D1171 allows.
- **Known limitations:** The click and scroll logic is unit-tested without a window; the forwarding from a real window has not been run here. The detail view has no rows to pick, so only the wheel works there. Board adoption is the next PR. Wasm size delta not measured (not a wasm crate).

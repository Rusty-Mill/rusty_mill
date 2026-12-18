---
category: Changed
changelog: The Wheelhouse Portfolio tab is built as a view tree and painted by the shared scene painter, with identical pixels (card #1854).
---
## 2026-12-18 - UI SDK U4: Portfolio view() returns a Node tree

- **Changed:** `portfolio::paint::view` returns a `Node` tree (panel, title, rows with a picked bar); `paint` composes it and draws the scene. A test holds it pixel for pixel to a kept copy of the old hand-placed painter at every scroll offset of a fixture (scale 1.5).
- **Known limitations:** Rows still scroll by whole rows (`skip`); wasm size delta not measured.

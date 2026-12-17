---
category: Added
changelog: rusty_render gains Node::custom and Frame::regions, a box the app paints itself with layout, hits and focus owned by the tree (card #1862).
---
## 2026-12-17 - UI SDK C: custom-paint node

- **Added:** `Node::custom(id)` is a focusable, hittable box the tree places; `compose` lists it in `Frame::regions` (`Region { id, rect, clip, at }`) so a host paints `scene.items[..at]`, then the region, then the rest. A region scrolled out of its clip is not listed. Additive; no signature changes.
- **Known limitations:** no terminal or editor code in this PR (the two call sites adopt it in later slices); no golden because the region draws nothing itself; wasm size delta not measured.

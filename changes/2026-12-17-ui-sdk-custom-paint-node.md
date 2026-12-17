---
category: Added
changelog: rusty_render gains Node::custom and Frame::regions, a box the app paints itself with layout, hits and focus owned by the tree (card #1862).
---
## 2026-12-17 - UI SDK C: custom-paint node

- **Added:** `Node::custom(id)` is a focusable, hittable box the tree places; `compose` lists it in `Frame::regions` (`Region { id, rect, clip, at }`) so a host splits the scene with `Frame::around(&region)` (the rest begins by re-applying the region's clip, since every backend submission starts unclipped) and paints the first part, the region inside `Region::clip`, then the rest. A region scrolled out of its clip is not listed. Additive; no signature changes.
- **Known limitations:** `Frame::around` splits at one region; for several, `Region::at` documents one ordered traversal of non-overlapping spans (verified by an offline two-region fixture), and the helper is not approved for integration yet; no terminal or editor code in this PR (the two call sites adopt it in later slices); no golden because the region draws nothing itself; wasm size delta not measured.

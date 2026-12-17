---
category: Added
changelog: rusty_render gains Node::scroll and Item::Clip: a scroll box clips and shifts its children on the CPU and wgpu backends (card #1852).
---
## 2026-12-17 - UI SDK U2: scroll and clip node

- **Added:** `Node::scroll(offset)` clips its children to its inner box and shifts them back by `offset` along its direction; children keep their natural size, content outside the box is culled from the scene and from hit-testing. New `Item::Clip(Option<Rect>)` and `Rect::intersect`. The CPU backend restores pixels outside the box; the wgpu backend splits runs and sets a scissor rect. `damage` treats a clip box as damage for what it clips.
- **Known limitations:** the Mill Board is not moved onto the node yet (open board PR touches the same painter); the wgpu scissor path is covered by batch tests only, since CI and this session have no GPU adapter for the golden; wasm size delta not measured. Text wrap is not added (no caller needs it yet).

---
category: Added
changelog: rusty_render Frame::with_flags applies the reduce-transparency and high-contrast flags to every glass item in one place (card #1851).
---
## 2026-12-17 - UI SDK U1: Frame::with_flags

- **Added:** `Frame::with_flags(Flags)` maps every `Item::Glass` through `Material::resolved`, so reduced transparency and high contrast hold on every backend. `Node::glass` already shipped with the Mill Board glass chrome. Additive; no signature changes.
- **Known limitations:** wasm size delta not measured (a loop over the scene items; no new dependency).

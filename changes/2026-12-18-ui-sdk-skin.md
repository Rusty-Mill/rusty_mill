---
category: Changed
changelog: The Mill Board and Portfolio painters take one `Skin` (chrome tokens and scale) instead of a `(&Chrome, f32)` tuple, and share one side margin (card #1853).
---
## 2026-12-18 - UI SDK U3: the Skin bundle

- **Changed:** `rusty_render::Skin { chrome, scale }` with `px()` and the shared `Skin::MARGIN`; `rusty_board_ui` and the Wheelhouse Portfolio painter take it. Output and goldens unchanged. Named `Skin` because `widgets::Look` already means a control's hover/focus/disabled state.
- **Known limitations:** Scope is Board and Portfolio only (Nano's choice); the rusty_term GUI keeps its tuples. Glass flags stay a separate argument. Wasm size delta not measured.

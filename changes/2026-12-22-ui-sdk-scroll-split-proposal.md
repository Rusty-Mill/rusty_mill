---
category: Changed
changelog: Design proposal for splitting scroll from layout between rusty_render and rusty_ui (card #1890).
---
## 2026-12-22 - Scroll split proposal (card #1890)

- **Changed:** `docs/projects/wheelhouse/ui-sdk-scroll-split.md` records the scroll split decision (offset primitive stays in `rusty_render`, behaviour in `rusty_ui`); no code change.
- **Known limitations:** scrollbars, clamping and offset state are not built yet; they arrive with the first widget that needs them.

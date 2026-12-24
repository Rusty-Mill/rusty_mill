---
category: Added
changelog: rusty_ui widget kit, first slice: checkbox and tabs as node builders (card #1865).
---
## 2026-12-24 - rusty_ui kit: checkbox and tabs (card #1865)

- **Added:** `rusty_ui::checkbox` and `rusty_ui::tabs`, node builders in the chrome's colours at the skin's scale. The caller keeps the state (checked, active tab) and rebuilds the tree; each control is a hit and focus target by the id it is given (tabs number from a first id). Nano's yes to a small first slice of each SDK card, starting here.
- **Known limitations:** no menu, tree, dialog, popover, tooltip, splitter, select or windowed list yet, and the checked mark is a filled inner square, not a stroked tick (the node tree has no vector item yet). No screen uses these.

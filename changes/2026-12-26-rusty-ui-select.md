---
category: Added
changelog: rusty_ui select trigger and option menu builders (card #1865).
---

## 2026-12-26 - rusty_ui select (card #1865)

Refs card #1865. `select` is the closed trigger (exact width, the current
choice cut with an ellipsis, a stepped down caret, an accent edge while open)
and `select_menu` the option popup, a `menu` with the selected option lit.
Stateless: the caller keeps the choice and whether the menu is open. For a
settings-page choice and an enum field in the plugin configuration dialog.
Splitter, tooltip, popover and overlay layer with focus trap follow.

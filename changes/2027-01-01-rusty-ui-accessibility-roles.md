---
category: Added
changelog: rusty_ui widgets carry accessibility roles and states in Frame::access, and Focus::ring draws a focus ring on any focused target (card #2024).
---
## 2027-01-01 - rusty_ui accessibility roles and focus ring

- **Added:** `rusty_render` `Role`, `Semantics` and `Access`, `Node::role` with `checked`, `selected`, `expanded` and `disabled`, and `Frame::access` (visible targets with role, name and state). The kit (checkbox, tabs, button, dialog buttons, menu items, select, tree rows) sets them.
- **Added:** `rusty_ui::Focus::ring` draws a two-tone ring (text colour, with a base line inside) over the focused target's box, so every kit widget shows keyboard focus.
- **Known limitations:** nothing consumes `Frame::access` yet (`rusty_board_web`'s mirror is not switched over, #1865); the host must call `Focus::ring` before drawing; the dialog panel and scrim have no role.

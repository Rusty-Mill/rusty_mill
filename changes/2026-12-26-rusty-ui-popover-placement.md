---
category: Added
changelog: rusty_ui floating-box placement and tooltip builder (card #1865).
---

## 2026-12-26 - rusty_ui placement and tooltip (card #1865)

Refs card #1865. `place` puts a popover, menu or tooltip beside its anchor:
the preferred side when it fits, else the opposite or the roomier one, slid
back inside the bounds along the other axis, never outside them, with bad
numbers giving an empty rect. `tooltip` and `tooltip_size` build the one-line
tooltip (cut to a maximum width, never a target). For the select menu under
its trigger and the tooltip of a toolbar button. The overlay layer with focus
trap remains.
`place` now states its input contract: finite values within `MAX_COORD` (1e9) and no negative extents, else an empty rect at the bounds' corner, so extreme finite values cannot overflow into non-finite placements.

---
category: Added
changelog: rusty_ui splitter builder and position clamp (card #1865).
---

## 2026-12-26 - rusty_ui splitter (card #1865)

Refs card #1865. `split` lays two panes in an exact box with a 6 px handle
between them (one focus target, the line in the accent while dragged), across
or down; `split_pos` clamps a dragged position to the panes' minimums.
Stateless: the caller keeps the position and moves it from the pointer. A box
under the handle's thickness has no target. For the sidebar beside the editor
and the terminal panel under it. Keyboard resizing needs arrow keys in
`Key` and follows. Tooltip, popover and overlay layer with focus trap remain.
Each pane is clipped to its share, painting and hits, so an oversized pane cannot reach over the handle or the other pane.
Splitter frames route through `reachable`, which drops focus targets a pane's clip hides entirely.

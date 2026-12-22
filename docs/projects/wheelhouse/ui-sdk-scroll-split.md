# UI SDK: splitting scroll from layout (proposal for card #1890)

Status: decided. Nano approved option 1 (decision card, 2026-12-22 21:46 UTC, message cmsg_01Kb6QkF4682cDRBLBgAVcwZXRYGfKf6Xk3Z37SJJ1iaXQ): the offset primitive stays in `rusty_render`, scroll behaviour lives in `rusty_ui`, and card #1890's acceptance reads "no scroll behaviour". Routing for wheel input (`Act::Scroll`) is already in `rusty_ui`; offset state, clamping and scrollbars are built there when a widget needs them.

## Where scroll is today

All in `rusty_render/src/tree.rs`:

- `Node::scroll(offset)` marks a box as a scroll box.
- `place` pushes `Item::Clip(view)` and records `Frame.scrolls` for the box's id.
- `place_children` subtracts `offset` from the main-axis start, and a scroll box never squeezes or stretches its children (`free = 0`).
- Children outside the view are culled.

Routing (moved to `rusty_ui` in this PR) reads `Frame.scrolls` and returns `Act::Scroll(dy)`. The caller owns the offset.

## Why it does not just move

Layout needs a box's size to be its content, not its view, and culling needs the shifted rects. That is a layout rule, not UI policy. A UI-layer scroll cannot reach it without `rusty_render` exposing it.

## Options

1. **Keep the primitive in render, move the policy.** `rusty_render` keeps `Node::scroll(offset)` as "a clipped, offset child box" (a drawing/layout primitive, like clip). `rusty_ui` owns everything with behaviour: offset state, clamping to content size, wheel/drag/keyboard handling, scrollbars, momentum, scroll-into-view. Cheapest; meets "no input routing or theming in render". `rusty_render` still has an offset parameter, so the acceptance line "no scroll offsets" is reworded to "no scroll behaviour".
2. **Generic offset in render.** Replace `scroll` with `Node::translate(dx, dy)` plus the existing clip. Render has no notion of scrolling; `rusty_ui::Scroll` builds it from `clip` + `translate` and reports `Frame.scrolls` itself from a region list. Purest, but it changes the `Node` API and every caller (board, host example, term) and needs the "never squeeze" rule expressed as a separate `Node::natural()` flag.
3. **Leave it.** Scroll stays in render; `rusty_ui` adds only new widgets on top. Zero churn, but #1890's acceptance stays unmet.

## Recommendation

Option 1 now: it meets the intent (behaviour lives in `rusty_ui`), is additive, and keeps goldens unchanged. Take option 2 only if a second consumer needs translation without clipping.

## Decision needed

Which option, and whether #1890 acceptance may read "no scroll behaviour" rather than "no scroll offsets".

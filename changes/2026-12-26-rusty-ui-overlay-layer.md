---
category: Added
changelog: rusty_ui overlay layer with a click-catching scrim and focus trap (card #1865).
---

## 2026-12-26 - rusty_ui overlay layer (card #1865)

Refs card #1865. `layer` puts content in a box over a view with a scrim that
catches clicks outside it (one hit target, not focusable). The layer is its
own tree, composed and routed on its own while open, so Tab and Shift-Tab wrap
inside it and nothing of the view behind is reachable; the view's `Focus` is
`Copy`, so the caller keeps it to restore on close. Content larger than its box
is clipped (painting and hits); a box with no area drops its content and its
tab stops. A dimmed modal scrim needs a translucent fill and follows with it;
Escape needs a key in `Key` and follows with arrow keys.
A layer's composed frame goes through `reachable` before routing, which drops the focus targets a clip hides entirely (the renderer lists them anyway).

---
category: Added
changelog: rusty_term GUI paints the LEL tab body (stage strip, intent, claims, inbox) from the merged view models; not wired to a window yet.
---
## 2026-12-02 - LEL tab body painter (card #1416)

- **Added:** `gui/lel_view.rs` paints the L1 body (gui-design D53-D58) into a pixmap under the strip: five-stage strip, read-only intent panel, claims map and the decision inbox with hittable rows, from `lel_map::Map` and `lel_tab::Tab`. No new colour (D54). Pure drawing: not reachable from a window yet, so there is no behaviour change.

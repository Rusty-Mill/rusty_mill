---
category: Added
changelog: rusty_ui rich text blocks draw inline images (card #1867).
---

## 2026-12-26 - rusty_ui image block (card #1867)

Refs card #1867. `Block::Image { width, pixels }` draws opaque pixels at their
own size (the renderer does not scale bitmaps), clipped to the block's width.

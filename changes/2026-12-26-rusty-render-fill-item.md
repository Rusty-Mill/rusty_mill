---
category: Added
changelog: rusty_render Item::Fill on the CPU and wgpu backends (card #1866).
---

## 2026-12-26 - rusty_render filled paths as a scene item (card #1866)

Refs card #1866. `Item::Fill { lines, color }`: closed polylines filled with
non-zero winding and an antialiased edge, painted by `Pixmap::fill_path` on the
CPU and, on wgpu, by the same `vector::fill_coverage` per pixel (full pixels in
a row merge into one quad). Damage bounds included.

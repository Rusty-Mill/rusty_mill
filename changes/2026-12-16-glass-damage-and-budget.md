---
category: Added
changelog: Render damage computation and a frame-budget check for the wgpu glass pass.
---
## 2026-12-16 - Glass damage tracking and frame budget

- **Added:** `rusty_render::damage(old, new)` returns the disjoint dirty rects between two scenes, widening to any glass that reads the changed area. `rusty_render_wgpu::Stats` counts passes, draws, copies, instance bytes and allocations per frame. A `budget` test records them for fixed scenes, and `render_budget.py` fails CI if a count is more than 15% worse than the base.
- **Known limitations:** no backend redraws partial regions yet; the wgpu pass still draws the full scene. The budget gates counts, not wall time, and the first run has no base to compare against. Panels closer than 48 px each need their own backdrop capture.

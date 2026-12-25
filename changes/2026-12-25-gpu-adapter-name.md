---
category: Added
changelog: "Wheelhouse logs which GPU adapter and backend each tab draws on, from the new `Gpu::adapter_name` (card #1846 follow-up)."
---
## 2026-12-25 - Wheelhouse names its GPU adapter

Card #1846 follow-up. `rusty_render_wgpu::Gpu::adapter_name()` returns the adapter's name and backend (empty if the device was handed in, not opened by `headless` or `Presenter`). Wheelhouse prints it once per tab when the GPU opens, so a capture can say which GPU drew. The software-rasteriser flag now comes from the same single `adopt` step.

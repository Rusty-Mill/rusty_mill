---
category: Added
changelog: The gallery example logs the GPU adapter's name and backend; rusty_render_wgpu's Gpu has adapter_name().
---
## 2026-12-25 - GPU adapter name in the gallery log

- **Added:** `Gpu::adapter_name()` (and `GpuPresenter::adapter_name()` in `rusty_render_host`) gives the adapter's name and backend, e.g. `AMD Radeon RX 7800 XT (Dx12)`. The gallery example prints it as `gpu: <name>` when the GPU path starts, so a run shows which adapter drew (card #1863 follow-up).
- **Known limitations:** Only the gallery logs it; Wheelhouse still prints no adapter name.

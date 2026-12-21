---
category: Added
changelog: "rusty_render_host: a GPU presenter (feature `gpu`) draws a frame onto the window with rusty_render_wgpu and falls back to the CPU presenter when there is no GPU (card #1863)."
---
## 2026-12-22 - Host: GPU presenter

- **Added:** feature `gpu` on `rusty_render_host`: `gpu::GpuPresenter::new(Arc<Window>, clear)` and `present(window, frame, font) -> Result<Presented, Error>`. It resizes the surface when the window size changes and reports a covered window as `Skipped`. `is_software()` says when the adapter is a software rasteriser so the app can keep the CPU presenter.
- **Added:** `rusty_render_wgpu::Presenter::for_window`, which makes the instance, surface, adapter, device and `Gpu` for a window. The host needs no direct wgpu dependency: it reaches wgpu 31 through `rusty_render_wgpu` only, and winit 0.30 hands over the window.
- **Changed:** `rusty_render_host` declares `rust-version = "1.90"`, which `rusty_render_wgpu` already needed.
- **Changed:** the `gallery` example uses the GPU with `--features softbuffer,gpu` and falls back to the CPU; it now declares `required-features = ["softbuffer"]`, so a plain `cargo check` no longer builds it.
- **Why:** card #1863 lists the wgpu presenter; Nano pointed to a machine with a GPU (2026-12-21).
- **Known limitations:** On the cloud machine there is no GPU, so only the fallback ran (`window surface: Failed to create surface…`, then CPU). The GPU path is run on a real GPU separately; see the PR. Lost-device recovery is the app's (it drops the presenter and falls back), not done here.

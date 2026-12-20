---
category: Added
changelog: "rusty_render_host: an optional CPU presenter (feature `softbuffer`) that rasterizes a frame with rusty_render and shows it in the winit window (card #1863)."
---
## 2026-12-20 - UI SDK H: the CPU presenter

- **Added:** feature `softbuffer` of `rusty_render_host` (implies `winit`; softbuffer 0.4, the version `rusty_term` already uses): `cpu::CpuPresenter::new(window, background)` and `present(frame, font, size)`, which paints the frame's scene over the background and shows it. It repaints the whole window; frames are on demand, so damage tracking waits for a measured need.
- **Changed:** `shell::App::present` now takes `&Arc<Window>` (the presenter's surface needs a shared window). The shell is unreleased, so nothing else depends on it.
- **Known limitations:** The rasterize and copy steps are unit-tested headlessly; the softbuffer surface and the winit loop have not run on a real display here. The wgpu 31 presenter, clipboard, dialogs, file drop, several windows, the title bar and Wheelhouse adoption are later PRs. Wasm size delta not measured (native-only, behind a feature).

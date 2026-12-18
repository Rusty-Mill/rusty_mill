---
category: Added
changelog: "rusty_render_host: an optional winit shell (feature `winit`) that turns window events into host events, drives the frame scheduler from the event loop and hands each frame to the app to present (card #1863)."
---
## 2026-12-18 - UI SDK H: the winit shell

- **Added:** feature `winit` of `rusty_render_host` (D1184, winit 0.30, the version `rusty_term` already uses): `shell::run(Config, impl App)`, the `App` trait (`view`, `update`, `present`) with a `Cx` giving size, scale, flags, the focus owner, the clock and the frame scheduler (animations and timers), window-creation failures returned as `Error::Window`, and the key, wheel and control-flow mappings. Idle windows sleep (`ControlFlow::Wait`); timers use `WaitUntil`.
- **Known limitations:** Compiled and unit-tested for the mappings only; no display or GPU here, so the loop itself is not run. Presenters (CPU and wgpu 31), clipboard, dialogs, file drop, several windows, the title bar, OS accessibility flags (winit 0.30 does not expose them) and Wheelhouse adoption are later PRs. Wasm size delta not measured.

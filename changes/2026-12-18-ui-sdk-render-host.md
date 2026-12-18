---
category: Added
changelog: New crate `rusty_render_host`, the pure core of the native UI host (window events to `Input`, on-demand frame scheduling, OS flags), with no windowing or GPU (card #1863).
---
## 2026-12-18 - UI SDK H: the host core

- **Added:** `rusty_render_host` (D1174, Nano's choice of a new crate above `rusty_render`): `HostEvent` and `HostKey` (what a window shell reports), `Host::handle` (routes an event through `Frame::route`, tracks size, scale, flags and focus), and `Frames` (a frame is due on a change, while animating, or when a timer fires; otherwise `Next::Idle`). Only dependency: `rusty_render`.
- **Known limitations:** First slice of H only. The winit/wgpu shell, clipboard, dialogs, file drop, several windows, the title bar and Wheelhouse adoption are later PRs; `ExternalTab` pointer forwarding needs its own go. Wasm size delta not measured.

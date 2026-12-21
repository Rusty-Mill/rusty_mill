---
category: Added
changelog: "rusty_render_host: a gallery example that runs the winit shell and CPU presenter, and Display for the shell's Error (card #1863)."
---
## 2026-12-20 - UI SDK H: the gallery example

- **Added:** `examples/gallery.rs` (`cargo run -p rusty_render_host --features softbuffer --example gallery`): three counters and a scrolling list on the host. It is the host's smoke test and logs each update and present to stderr.
- **Fixed:** `shell::Error` now implements `Display` and `std::error::Error`; callers could not print it.
- **Verified:** run on a virtual X display (Xvfb) with input injected through XTEST: the window opens at its size, clicks count and focus, Tab and Enter move focus and activate, the wheel scrolls, and each change presents one frame. No GPU here, so the wgpu path is untested.
- **Known limitations:** On Xvfb one wheel notch arrived as two scroll updates; not yet shown whether a real X server does the same. Wasm size delta not measured (native example).

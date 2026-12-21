---
category: Fixed
changelog: wheelhouse built with --features gpu can now draw its window on the GPU with --gpu, not only the board.
---
## 2026-12-21 - wheelhouse's gpu feature reaches the window

- **Fixed:** `wheelhouse`'s `gpu` feature enabled only the board's wgpu path. rusty_term's `gui-gpu` was never on, so `--gpu` could not select the window's GPU renderer and the tab strip read `CPU`. `gpu` now also enables `rusty_term/gui-gpu`.
- **Use:** `cargo build --release -p wheelhouse --features gpu`, then `wheelhouse --gpu`. Nano's screenshot (2026-12-21) showed `CPU  ·  1 client attached` on the strip.
- **Tests:** `cargo check -p wheelhouse --features gpu`; no logic changed.

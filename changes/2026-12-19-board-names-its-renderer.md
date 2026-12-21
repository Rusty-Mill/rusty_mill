---
category: Added
changelog: The Mill Board header says GPU or CPU, so you can see what draws the board (card #1874).
---
## 2026-12-19 - The board header names its renderer

- **Added:** `Shown::backend` (`Option<&'static str>`, `None` by default) and, when set, the header shows it right after the project: `wheelhouse  ·  GPU  ·  Enter opens a card, ...`. Wheelhouse sets it from `Raster::backend()`: `GPU` when the board's GPU painter is open, `CPU` when there is no adapter, it is switched off (`WHEELHOUSE_GPU=0`), the build has no `gpu` feature, or the GPU failed. Nano (2026-12-19): "We also need some type of indication somewhere if it is on cpu or gpu".
- **Software adapters:** an adapter that is a software rasteriser (lavapipe, Windows WARP) draws on the CPU, so it reads `CPU (software)`, not `GPU`. `rusty_render_wgpu::Gpu::is_software()` reports it, set by `Gpu::headless` from the adapter's device type; `Gpu::new` cannot know and says `false`. Codex P2 on the PR.
- **Fail-safe:** the label is read again after painting; if the GPU gave up mid-frame the board is painted once more saying `CPU`.
- **Where:** the header note, not a new widget; it is cut from the end when narrow, so the tag stays. Other readers of `rusty_board_ui` see no change (`None` adds nothing).
- **Tests:** the header names `GPU` and `CPU` when given and nothing when not; the raster reports `CPU` with the GPU off, `GPU` with a painter open and `CPU (software)` with a software one (checked by hand on lavapipe).

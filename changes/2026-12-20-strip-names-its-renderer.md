---
category: Added
changelog: The window tab strip says what draws the window, GPU, CPU or CPU (software), before the clients line.
---
## 2026-12-20 - The tab strip names its renderer

- **Added:** the strip's right-hand group reads `GPU  ·  1 client attached`, `CPU  ·  ...` or `CPU (software)  ·  ...`. `Renderer::backend()` (default `CPU`) is overridden by the GPU renderer, which says `CPU (software)` when the adapter's device type is `Cpu` (lavapipe, WARP), so a software rasteriser is not called a GPU. `strip::Look::backend` carries it. Nano (2026-12-20): "yes on the windows strip too", after the same tag on the Mill Board header (PR 2485).
- **Limits:** the tag lives on the clients line, which already yields first when the strip is crowded (D1088), so in a very narrow window the tag goes with it; the board header keeps its own.
- **Tests:** the strip's pixels change and its click targets do not when a backend is named; the label joins as `GPU  ·  1 client attached`.

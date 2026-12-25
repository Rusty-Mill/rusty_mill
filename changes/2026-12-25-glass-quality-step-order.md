---
category: Added
changelog: "rusty_render_wgpu: the quality step gives opted-in content panels up before chrome (`Quality::ChromeOnly`); Wheelhouse times the GPU frames of a tab with a see-through panel (card #1846)."
---
## 2026-12-25 - Glass quality step: panels before chrome

- **Added:** `rusty_render_wgpu::Quality::ChromeOnly`, between `Glass` and `Fallback`, with `Quality::lower()`, `panels()` and `blurs()`. `Gpu::frame_took` now steps down one level after three slow frames in a row (it went straight to `Fallback`), and the next step needs a new run. At `ChromeOnly` chrome is still blurred; the renderer cannot tell a panel from chrome, so the caller draws its opted-in panel opaque.
- **Added:** `glass::Panel` (`Blurred`, `Plain`, `Off`) tells `paint_for`'s scene closure how its panel is drawn: `Off` once the GPU reports it has given panels up. The Board and Portfolio painters use it. Only a tab with an opted-in panel times its GPU frames, so the default (opaque) tabs behave as before.
- **Why:** card #1846 (D1142, D1232): the quality step drops opted-in panels before chrome.
- **Known limitations:** the step does not go back up by itself, and nothing retries, so a slow machine keeps panels opaque until the window is reopened. Not yet measured on a real GPU.

The Let Em Loose tab stays opaque: `panel_opacity` is ignored there and the doc says so (Q1062).

The default opaque Board panel is not timed either: it paints through the untimed path, as Portfolio does, so only a tab that opted a panel in can step the quality down.

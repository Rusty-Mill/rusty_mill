---
category: Changed
changelog: The Wheelhouse Mill Board tab now draws its header and column strip as glass, and cards scrolled off the top are seen blurred under the column strip (glass L5, card #1845).
---
## 2026-12-17 - Glass on in the Wheelhouse board tab

- **Changed:** the board's raster (`board/raster.rs`) now paints with `scene_with`/`paint_with`, so the header and column strip are glass over the accent wash, on the GPU path (L2 pass) and the CPU fallback (translucent fill). Switch it off with `WHEELHOUSE_GLASS=0`. `WHEELHOUSE_REDUCE_TRANSPARENCY=1` makes the chrome opaque; the OS reduced-transparency and increased-contrast settings are not read yet (card #1843), so that variable is the way to ask until they are.
- **Added:** in `rusty_board_ui`, once the list is scrolled, the card just above the first one shown is drawn as two lines inside the column strip, under the glass, so cards are seen to pass beneath it. Whole rows scroll, so it is the one row above the first, laid out to fit the strip, not cropped. It is absent at the top of the list, on the plain tab and under opaque chrome. `rusty_board_ui` re-exports `Flags`.
- **Unchanged:** text on the bars stays the primary text colour (muted and accent text still fail 4.5:1 over the worst backdrop), content stays opaque, the plain `view`/`scene`/`paint` stay opaque.
- **Tests:** the host switch and the reduced-transparency variable; the glass raster differs from the plain one; the peek is under the strip when scrolled and absent at the top, plain and opaque. The GPU-versus-CPU raster test now compares the plain board, since glass differs by design (the glass pass has its own goldens).
- **Known limits:** not seen on a real GPU or on screen here; OS probes for reduced transparency are still to do (card #1843).

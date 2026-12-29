---
category: Changed
changelog: Glass on the tab strip, block headers and settings bars shows its accent wash; dim labels on those bars are lifted so they keep 4.5:1.
---

## 2026-12-26 - Glass chrome shows its wash

Nano (2026-12-26): the glass "has never looked like anything". The pixmap-painted bars
(window tab strip, terminal block headers, settings bars) had nothing behind them but a
faint wash under a fill that hid 85% of it. The wash peak is now 0.8 (was 0.55), the
block header takes 0.75 of it (was 0.5), and the fill on these bars is 0.7 opaque (was
0.85; `Chrome::glass` and the board are unchanged). Labels on these bars use `muted`
lifted 80% toward `text`, so the real-pixel contrast tests (4.5:1) still hold.

- **Known limitations:** the wash is a gradient on a flat window, not a real backdrop, so
  this is a stronger tint, not blur. Portfolio and LEL bars (wheelhouse `glass.rs`) are not
  changed here. Real glass needs something varied behind the window.
- **Fixed:** the branch, spinner and check glyphs on a glass block header are held at 3:1 against the brightest part of the wash, without changing the wash colour.

---
category: Added
changelog: The window tab strip is glass over a soft accent wash on every tab, opaque under reduced transparency or high contrast (card #1885).
---
## 2026-12-18 - Glass window tab strip

- **Added:** the Wheelhouse window's tab strip (`gui/strip.rs`) paints its band as chrome glass over a soft accent wash, the same wash as the board bars (D1163, D1186): 12 strips from `frame` toward the accent, peak 0.22, brightest a quarter across, under a translucent `frame` fill at the chrome glass opacity and a bottom rim. It shows on every tab, the terminal tab included.
- **No blur:** the strip is a CPU-painted image with nothing behind it to blur, so it is the translucent fill over the wash, never a fake blur (D1132). The tint stays the `frame` token, so chips and tabs keep their contrast.
- **Opaque cases:** `Look.glass` carries the flags from `glass_flags::flags(&config)`; reduced transparency or high contrast, and `None`, keep the plain `frame` band as before.
- **Tests:** the wash peaks a quarter across and is gone at the far edge; both opaque flags give a plain band; muted text keeps 4.5:1 against every pixel of the glass band's top row.
- **Not here:** board sheets, popovers and toasts (no nodes yet) and the real-GPU look check stay on cards #1885 and #1874.

---
category: Changed
changelog: The glass wash behind the board bars and the window tab strip is strong enough to see (card #1885, #1874).
---
## 2026-12-19 - Make the glass wash visible

- **Changed:** on a real GPU (Nano, 2026-12-19) neither the window tab strip nor the board header looked different from plain. The wash peaked at 22% accent under an 85% opaque fill, so about 3% accent reached the eye. The board wash now peaks at 0.8 (about 12% accent through the glass) and the strip's at 0.5 (about 7%).
- **Why two numbers:** the board bars carry primary text and accent only, which hold 7.9:1 and 4.4:1 at the board's peak (default dark palette, measured). The strip also carries muted labels, whose 4.5:1 floor caps its wash near 0.5; the strip's contrast test pins that. A stronger strip glow needs a lighter tint or other label colours, which is Nano's call.
- **Tests:** the pinned pixel fingerprint of the washed board moves on purpose; the strip's contrast test still holds 4.5:1 for muted text.

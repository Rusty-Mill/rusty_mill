---
category: Added
changelog: rusty_term block headers draw as glass over the accent wash (opaque under reduced transparency or high contrast); the grid stays opaque.
---
## 2026-12-24 - Glass chrome on the terminal block headers

- **Added:** each block's header is the translucent `base` tint over a soft accent wash, as the tab strip's band is (card #1950, D1132, Nano's look decision D1247). The grid, selection and the frame under the header are unchanged. Reduced transparency or increased contrast keep the header opaque. Muted and primary text keep 4.5:1 over the wash.
- **Known limitations:** like the strip, a tint over a wash with no blur (nothing is behind a block to blur); no Beast capture or design-expert review yet.

---
category: Changed
changelog: A test now pins which text colours hold their contrast floor over chrome glass (card #1874).
---
## 2026-12-17 - Which text holds on glass, measured

- **Tests:** for the default palette, the current chrome glass opacity and two sampled backdrops (black and white behind the glass), accent text holds its 3:1 floor in dark and light, and primary text holds 4.5:1 (already tested); muted text does not hold 4.5:1 in dark. Measured in dark: muted is 2.82 at 0.85, 3.91 at 0.95 and 4.03 at 0.96, and reaches 4.54 only when fully opaque. These are the sampled figures, not a proof for other palettes or opacities.
- **Result:** the rule stays as it was built: glass bars carry primary text (and accent where its 3:1 floor applies); muted text stays on opaque surfaces. If the opacity or palette changes so muted holds, the test fails: that is a signal to re-evaluate which text glass may carry, not approval by itself.
- No behaviour change.

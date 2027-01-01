---
category: Fixed
changelog: rusty_ui text layout, hit testing and rich-text wrap now measure long lines in linear time instead of quadratic.
---
## 2027-01-01 - Linear text layout on long lines

- **Fixed:** `TextLayout::new`, `offset_at` and `rich::wrap` summed advances instead of remeasuring a growing prefix or cloned line per character and word (card #2027).
- **Known limitations:** `TextLayout` now expects a measure additive per character (no cross-character kerning); `rich::wrap` expects a subadditive measure.

---
category: Added
changelog: rusty_ui gains TextLayout::new_additive and wrap_additive, linear-time layout and wrap of long lines for additive measures.
---
## 2027-01-01 - Linear text layout on long lines

- **Added:** `TextLayout::new_additive` (its `offset_at` and `vertical` follow) and `rich::wrap_additive` sum one advance per character or word instead of remeasuring a growing prefix or line, so a minified file or URL costs linear time (card #2027).
- **Known limitations:** `TextLayout::new` and `wrap` are unchanged and keep their exact, kerning-safe contract, so they stay quadratic on very long lines. The additive paths are for measures where joined text is the sum of its parts. No app calls either yet.

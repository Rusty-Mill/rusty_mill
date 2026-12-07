---
category: Added
changelog: rusty_term --import-theme converts a Ghostty or iTerm2 colour scheme into a theme file (C61 T2).
---
## 2026-12-07 - Import Ghostty and iTerm2 themes

- **Added:** `rusty_term --import-theme <file>` writes `themes/<name>.toml` from a Ghostty theme or an `.itermcolors` file. Hand-written parsers, no new dependency.
- **Known limitations:** sRGB colours only; Ghostty palette entries above 15 and non-colour keys are skipped; binary plists are refused (export as XML); an existing theme file is never overwritten.

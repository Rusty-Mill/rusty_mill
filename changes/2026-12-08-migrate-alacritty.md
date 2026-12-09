---
category: Added
changelog: rusty_term --migrate alacritty maps an alacritty.toml to config.toml, as a dry run or with --migrate-write.
---
## 2026-12-08 - Config migration from Alacritty (C60, slice 5)

- **Added:** `rusty_term --migrate alacritty` reads `alacritty.toml` and maps font size, opacity, padding (x), a plain shell program, primary and cursor colours and the normal and bright ANSI colours. Same dry-run default and `--migrate-write` backup as the other sources (card #689).
- **Known limitations:** font family, key bindings and everything else are listed as not mapped. Alacritty's `import` files are not followed, and comments, multi-line strings and arrays are read by a small TOML scanner so they never leak settings. WezTerm and iTerm2 follow in later slices.

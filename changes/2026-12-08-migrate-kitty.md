---
category: Added
changelog: rusty_term --migrate kitty maps a kitty.conf to config.toml, as a dry run or with --migrate-write.
---
## 2026-12-08 - Config migration from kitty (C60, slice 4)

- **Added:** `rusty_term --migrate kitty` reads `kitty.conf` and maps font size, opacity, padding, shell, foreground, background, cursor and `color0` to `color15`. Same dry-run default and `--migrate-write` backup as the Ghostty slice (card #689).
- **Known limitations:** `include` files are not followed, `font_family` and `map` binds are listed as not mapped. Alacritty, WezTerm and iTerm2 follow in later slices.

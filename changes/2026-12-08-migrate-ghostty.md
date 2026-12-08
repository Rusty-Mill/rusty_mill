---
category: Added
changelog: rusty_term --migrate ghostty maps a Ghostty config to config.toml, as a dry run or with --migrate-write.
---
## 2026-12-08 - Config migration from Ghostty (C60, slice 3)

- **Added:** `rusty_term --migrate ghostty [--migrate-file PATH] [--migrate-write]` (card #689). It reads Ghostty's `config`, prints the equal `config.toml` lines and lists what it could not map, with line numbers. `--migrate-write` copies `config.toml` to `.bak` first, then adds the settings and keeps comments and other keys.
- **Known limitations:** font size, opacity, padding, shell command and colours map. A named `theme`, `font-family` and key binds are listed as not mapped; import a theme file with `--import-theme`. kitty, Alacritty, WezTerm and iTerm2 follow in later slices.

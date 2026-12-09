---
category: Added
changelog: rusty_term --migrate wezterm maps literal settings in a wezterm.lua to config.toml, without running the Lua.
---
## 2026-12-08 - Config migration from WezTerm (C60, slice 6)

- **Added:** `rusty_term --migrate wezterm` reads `wezterm.lua` as text and maps top-level `config.NAME = literal` settings: font size, background opacity, a one-element `default_prog`, and `colors` (foreground, background, cursor_bg, ansi, brights). Same dry-run default and `--migrate-write` backup as the other sources (card #689).
- **Known limitations:** the Lua is never run. Anything inside a function or other block, any call, variable or concatenation, and any setting written twice, in any form, is listed as not mapped with its line. `color_scheme`, fonts and key binds are listed too. iTerm2 and herdr follow in later slices.

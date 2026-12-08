---
category: Added
changelog: rusty-mux-ctl migrate zellij maps a zellij config.kdl to rusty_mux binds.
---
## 2026-12-07 - Config migration from zellij (C60, slice 2)

- **Added:** `rusty-mux-ctl migrate zellij [PATH] [--write]` (card #689) reads `~/.config/zellij/config.kdl`, prints the equal `config.json` and lists what it could not map, with line numbers. `--write` behaves as for tmux.
- **Known limitations:** only binds live in the normal mode map; other zellij modes, and zellij's built-in defaults, are not migrated. `MoveFocusOrTab` keeps only its focus move.

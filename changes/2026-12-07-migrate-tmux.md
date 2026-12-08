---
category: Added
changelog: rusty-mux-ctl migrate tmux maps a tmux.conf to rusty_mux binds, as a dry run or with --write.
---
## 2026-12-07 - Config migration from tmux (C60, slice 1)

- **Added:** `rusty-mux-ctl migrate tmux [PATH] [--write]` (card #689). It reads `~/.tmux.conf` (or PATH), prints the equal `config.json` and lists what it could not map, with line numbers. With `--write` it adds the binds to the config file after a `.bak` copy and keeps any key sequence already bound.
- **Known limitations:** only the prefix and bindings of pane commands map; tmux options, other key tables, chained commands and `unbind` are listed as not mapped. The other sources (Ghostty, zellij, WezTerm, kitty, Alacritty, iTerm2, herdr) follow in later slices.

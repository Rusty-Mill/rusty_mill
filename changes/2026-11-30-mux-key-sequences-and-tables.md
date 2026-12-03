---
category: Added
changelog: rusty_mux key bindings can be multi-key sequences and modal key tables; the terminal client honours them (C43, slice 1).
---
## 2026-11-30 - Key sequences and key tables for rusty_mux (C43, slice 1)

- **Added:** `binds` take `table` and `keep`, and the actions `client:NAME` and `table:NAME`; `rusty_mux_client::keymap` matches sequences (`ctrl+b>c`), Esc cancels, and the terminal client runs them before typing reaches the block. The built-in Ctrl-] prefix is unchanged. `rusty-mux-ctl config list` shows a binding's table.
- **Changed:** `rusty_mux_client` depends on `rusty_mux_script` (in-workspace).
- **Known limitations:** the GUI, the hint display, shortcut recording and the `keymap-changed` event come in later slices; a binding that runs a server action rings the bell in the terminal client.

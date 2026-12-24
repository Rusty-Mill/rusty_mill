---
category: Added
changelog: New rusty_workbench crate: a command registry and keybindings with user overrides (card #1868, first slice).
---
## 2026-12-24 - rusty_workbench: commands and keybindings (card #1868)

- **Added:** `crates/libs/ui/rusty_workbench`, no dependencies, in the workspace (Nano's go, D1249). A `Registry` of commands by stable id, a `Chord` read from and written as `ctrl+shift+p`, and a `Keymap` of defaults with user overrides that rebind, add or unbind a chord. Unknown commands and default conflicts are returned as `Problem`s, not dropped.
- **Known limitations:** slice one of #1868: layout, tabs and settings are not here yet, and no screen uses it; Wheelhouse adoption is a later slice.

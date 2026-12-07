---
category: Changed
changelog: Renamed the mux GUI client rusty-mux-gui to wheelhouse (crate, binary and directory); no behaviour change.
---
## 2026-12-07 - Rename rusty-mux-gui to wheelhouse

- **Changed:** crate `rusty_mux_gui` and binary `rusty-mux-gui` are now `wheelhouse`, moved to `crates/apps/wheelhouse` (card #1704, Wheelhouse decisions `names`, `no-alias`). `rusty_term --gui` now starts the sibling `wheelhouse` (else the one on `PATH`); its messages, temp names and docs use the new name. No behaviour, protocol or UI change. `check_workspace_layers.py` exempts `wheelhouse` (the app shell) from the cross-family apps rule; no other crate is exempt.
- **Known limitations:** no `rusty-mux-gui` alias; an old `rusty-mux-gui` binary beside `rusty_term` is no longer started. The binary never read a config path named after itself, so no config fallback was needed here; the `[lel]` fallback belongs to the tab move (#1705).

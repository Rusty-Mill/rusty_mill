---
category: Changed
changelog: Renamed the mux GUI client rusty-mux-gui to wheelhouse (crate, binary and directory); no behaviour change.
---
## 2026-12-07 - Rename rusty-mux-gui to wheelhouse

- **Changed:** crate `rusty_mux_gui` and binary `rusty-mux-gui` are now `wheelhouse`, kept in the rusty_mux family at `crates/apps/rusty_mux/crates/wheelhouse` (card #1704, Wheelhouse decisions `names`, `no-alias`). `rusty_term --gui` now starts the sibling `wheelhouse` (else the one on `PATH`); its messages, temp names and docs use the new name. No behaviour, protocol or UI change.
- **Known limitations:** the decision `names` asks for `crates/apps/wheelhouse`, but `check_workspace_layers.py` forbids an apps crate depending on another apps family, so the directory stays under `rusty_mux` until Nano decides on a policy change. No `rusty-mux-gui` alias; an old `rusty-mux-gui` binary beside `rusty_term` is no longer started. The binary never read a config path named after itself, so no config fallback was needed here; the `[lel]` fallback belongs to the tab move (#1705).

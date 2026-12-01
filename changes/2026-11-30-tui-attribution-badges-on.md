---
category: Changed
changelog: The TUI workspace tree marks which agent block changed what by default; RUSTY_MUX_ATTRIBUTION=off turns it off (#1573).
---
## 2026-11-30 - TUI attribution badges on by default

- **Changed:** the TUI workspace tree now asks `terminal.workspace-touched-by` whenever the server grants `Features::WORKSPACE_ATTRIBUTION`, unless `RUSTY_MUX_ATTRIBUTION=off`. Nano gave the go on 2026-11-30, after the Q111 builder-layout check (#2017). No wire change.
- **Known limitations:** on the builder layout the server needs `--git-base` (D389) or the tree stays unbadged; untracked files and committed changes are not badged (Q110); the GUI badge look is not built.

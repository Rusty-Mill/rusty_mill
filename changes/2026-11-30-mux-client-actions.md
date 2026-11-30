---
category: Added
changelog: rusty_mux clients can list another client's actions and ask it to run one, with `rusty-mux-ctl client actions` and `client run` (C44).
---
## 2026-11-30 - Client actions (mux C44, card #575)

- **Added:** `Features::CLIENT_ACTIONS` (bit 62) with `SetActions`, `ListActions`, `RunAction` and the server's `ActionRun`. `rusty-mux-ctl client actions CLIENT` lists the actions a window or terminal client can run, and `client run CLIENT ACTION` asks it to run one. The TUI tells its prefix actions and the GUI its palette commands. Only the client's own account, or the server's own, may ask.
- **Known limitations:** the wire is Proposed until Nano accepts it. Actions carry names only, no descriptions or arguments. The GUI skips an action while a dialog is open.

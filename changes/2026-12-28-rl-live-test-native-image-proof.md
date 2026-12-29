---
category: Changed
changelog: rl_live_test proves a delegated Epic game's image through a query handle and accepts a hidden command line, with the operator's PID confirmation (card #1996).
---
## 2026-12-28 - rl_live_test: native image proof for Epic's delegated game (card #1996)

- **Changed:** a live run on Beast showed Windows hides Epic's delegated game: CIM returns an empty image path and command line, and `Get-Process.Path` is empty, while `QueryFullProcessImageName` on a handle opened by the script returns the expected image. The pinned-image check now falls back to `QueryFullProcessImageName` on the retained pinned handle when `Get-Process.Path` is empty (a readable wrong path still refuses; unreadable by both refuses). The command-line-equals-Init-line check is skipped only for a delegated game whose command line CIM returns empty; a readable one must still match and a direct child's must always be readable. Everything else (one game, 0-180 s after launch, Epic or exited parent, operator typing the exact PID) is unchanged. The `DIAG` line also reports the native image query outcome.
- **Known limitations:** a same-account launch with the same hidden command line passes the same checks, so the operator's typed PID remains the authorisation. Offline pwsh tests only; the typed-PID live run is not yet done.

---
category: Changed
changelog: The builder launcher checks a launch fence before each step that takes something and saves its row only if the launch is still current.
---
## 2026-12-07 - Builder launcher: launch fence wired in (card #1635)

- **Changed:** `rusty_orch builder` writes a launch record at admission (`launch_by` ten minutes on), fences prepare, hold and open (a stale generation, a row that is no longer admitted, or a passed `launch_by` ends the session `failed` with what it took given back), records `open_by` before the open, and saves each row as a compare-and-set on the launch generation and a live row, binding the mux block at the `running` save. `orch_lens::launch::reconcile` now looks up, rather than aborts, an `admitted` row whose open was authorized.
- **Known limitations:** nothing runs the reconciler yet, so a crashed launch still keeps counting against limits (D189) until it does. The `admitted` to `running` row move still follows the open.

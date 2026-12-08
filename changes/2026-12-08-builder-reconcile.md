---
category: Added
changelog: `rusty_orch builder reconcile` ends, once, the builder sessions a crash left stuck, and builder launches now carry the mux idempotency key.
---
## 2026-12-08 - `rusty_orch builder reconcile` (card #1635)

- **Added:** `rusty_orch builder reconcile <config> --dir … --task … --state … --mux-ctl … [--mux-socket …]`, a one-shot with no loop and no long-lived process (Nano's card tap of 2026-12-08, `lel:1635:reconciler-command-and-mux-key`). It applies the decisions `orch_lens::launch::reconcile` already makes: an admitted session never opened and past `launch_by` ends `aborted`; one whose open was authorized and is past `open_by` is looked up in the mux by its key (`<board hash>:<claim>:<n>:<generation>`), an ended block is bound and ends it, while no block, a live block (adopting it is not built) and an unreachable mux all leave it: absence is not proof, since the launch may predate keys or be paused before its open. Each change is a compare-and-set that moves the launch's generation, so a launcher that wakes later is refused. One line per decision.
- **Changed:** the builder's `own` launch now passes the key, so it needs a mux that offers `LAUNCH_KEY` (#2253); against an older mux the launch is refused before any run. `rusty-mux-ctl launch-key KEY` prints the block a key is on and whether it exited, and fails on a server that offers no keys, so a missing key is never read as "none".
- **Known limitations:** an abort frees the row and fences the launcher; the BBP slot and credentials die with the launcher's process, and a launcher that is alive but hung is stopped by the fence, not killed. Nothing runs it on a timer: the owner schedules it.
- **Changed:** a launcher whose `running` save fails for any reason, including a fence the reconciler set, stops and releases its block and runs no turn.

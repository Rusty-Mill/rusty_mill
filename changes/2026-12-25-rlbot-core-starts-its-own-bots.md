---
category: Added
changelog: rb_rlbot_core --match starts the bots a match file names, stops them when the match ends or one dies, and has --wait-for-observers.
---
## 2026-12-25 - rb_rlbot_core starts its own bots from a match file

- **Added:** `rb_rlbot_core --match MATCH.TOML` reads the match and bot files (`rb_rlbot_match`), starts each bot's
  `run_command` with `RLBOT_SERVER_PORT` and `RLBOT_AGENT_ID` (`rb_rlbot_launch`), and asks them to stop, best effort, when the match ends, core is
  stopped (on Linux, SIGINT or SIGTERM), or a bot ends with a failure, which is an error naming the bot. `--wait-for-observers N` holds the match until N
  anonymous clients (a runner or logger) have joined, so an observer sees it from the first packet. The first-slice test now
  runs two `rb_chaser_bot` processes started by core itself: ball hit by frame 3250, identical packets over two runs.
- **Known limitations:** teardown follows `rb_rlbot_launch`'s Linux contract (README "Limits", D1268): best effort over
  numeric process-group ids that can be reused, with an incomplete `/proc` scan; no clean `Ok` proves the bots are gone; cars other than RLBot bots and `[[scripts]]` are refused; a bot that exits with status 0 mid-match is
  not an error (core keeps waiting, as RLBot core does); Windows teardown tracks the shell's tree only while the shell lives,
  SIGHUP and SIGKILL to core, and any termination off Linux, leave the bots running; the launcher's
  Windows path is only linted (clippy) in CI, not run.

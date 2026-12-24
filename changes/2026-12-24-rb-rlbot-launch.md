---
category: Added
changelog: rb_rlbot_launch: starts, watches and stops RLBot v5 bot processes from a bot.toml (card #1353).
---
## 2026-12-24 - rb_rlbot_launch: bot process lifecycle

- **Added:** crate `rb_rlbot_launch` with `Launcher`: runs a bot's `run_command` through the shell in its `root_dir` with `RLBOT_SERVER_PORT`, `RLBOT_AGENT_ID` and its configured environment, reports non-zero exits as errors naming the bot, stops politely then kills after a timeout, and kills every child on drop. On Unix the launcher owns the process group until it is confirmed empty, so descendants that outlive their shell, or ignore `SIGTERM`, are still killed; teardown failures are returned, not swallowed.
- **Known limitations:** no sandbox; Windows tree teardown (`taskkill /T`) is not verified and does not track descendants of an already-exited shell; the Windows polite stop rarely reaches console programs, so the timeout kill is the usual path; the chaser test still spawns its bot itself.
- **Fixed:** a bot whose `root_dir` is empty (a bare `bot.toml` path has an empty parent folder) now starts in the current directory instead of failing with a spawn error.

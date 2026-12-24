# rb_rlbot_launch

RLBot v5 bot and script process lifecycle (RLBOT-PORT.md build step 4, second half). No dependencies beyond `rb_rlbot_match`.

- **API:** `Launcher::new(port)`, `start_bot(&BotConfig)` / `start(&ProcessSpec)`, `poll()` (reaps and reports `Exit`s), `wait_all(timeout)`, `shutdown(grace)`. Drop kills every child still owned.
- **Contract:** `run_command` (`run_command_linux` on Linux) runs through `sh -c` / `cmd /C`, working directory `root_dir`, environment plus `[settings.environment]` plus `RLBOT_SERVER_PORT` and `RLBOT_AGENT_ID`. The command string is passed verbatim; nothing is interpolated. An empty or absent command launches nothing.
- **Errors** always name the bot: `Spawn`, `Failed` (non-zero or signal), `Timeout`.
- **Shutdown:** Unix children lead a process group; `SIGTERM` to the group, then `SIGKILL` after the grace period. Windows uses `taskkill /T`, then `/F`; console programs usually ignore the polite one, so the kill is the normal path there. Both use the system `kill` / `taskkill` (no `unsafe`, no dependency).
- **Out of scope:** sandboxing bots; hivemind grouping; `script.toml` contents (scripts start through `ProcessSpec`); starting the game.
- **Test probe:** `rb_launch_probe` is a tiny test-only binary the integration tests launch.

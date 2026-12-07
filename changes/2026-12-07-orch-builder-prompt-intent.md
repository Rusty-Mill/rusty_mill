---
category: Fixed
changelog: The builder prompt names `INTENT.md` and carries the claim's dependency texts (D352 item 1).
---
## 2026-12-07 - orch: builders read INTENT.md and their claim's dependencies

- **Fixed:** `rusty_orch builder run`'s prompt tells the builder to read `INTENT.md` first when the session's worktree has it, and lists the texts of the claim's dependencies that are on the board (D352 item 1). Until now the prompt carried only the claim text, so in the 2026-12-01 and 2026-12-07 toy runs the builders never saw the brief and guessed its rules.
- **Not in this change:** D352 item 1's failing-profile counts on a retry, and item 2, the toy run committing its brief as `INTENT.md` (the toy-run script, #2155).
- **Tests:** the prompt has no `INTENT.md` line and no dependency list when there are none, and has both when there are.

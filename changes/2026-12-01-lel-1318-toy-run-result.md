---
category: Changed
changelog: The #1318 toy-run page records the paid rerun's result and the gaps its read-back found.
---
## 2026-12-01 - #1318 toy run result

- **Changed:** `1318-toy-run.md` now records both paid runs. The first was a launch failure (`EAI_AGAIN`) with 0 spent. The rerun on 2026-12-01 ended `LAUNCH PASS` with two stored candidates. The page also lists what the read-back flagged: no shell in the jail (no `/dev` or `/tmp`), no brief for the builders, no candidate on the card, no usage from the adapter, a misleading release note, and a builder's attempts to get around the jail.
- **Changed:** three `[default]` decisions cover the follow-ups: jail `/dev` nodes and a per-session `TMPDIR` (#1412), the builder prompt's inputs, and `release` skipping a block that already exited. The script's closing hint now points to `bbp why --claim` for candidates, not to a task-card field that doesn't exist.

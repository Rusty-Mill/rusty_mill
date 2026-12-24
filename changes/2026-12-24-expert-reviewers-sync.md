---
category: Added
changelog: Add six read-only expert PR reviewers (conhost, mux, mill-board, rusty-tokio, rocket-league, bbp-swf) synced from Expert-Agents.
---
## 2026-12-24 - Expert PR reviewers synced from Expert-Agents

- **Added:** Claude subagents and Codex twins under `.claude/agents/` and `docs/agents/reviewers/`, plus `.claude/hooks/expert-readonly-guard.py`, copied by `python3 -m sync` (Expert-Agents `93b5928`).
- **Known limitations:** each is a caveated, author-run archive; they never replace CI, D4, owner confirmation or the merge queue.

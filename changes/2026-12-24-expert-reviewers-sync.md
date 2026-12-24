---
category: Added
changelog: Add conhost, mux and rusty-tokio read-only expert PR reviewers synced from Expert-Agents.
---
## 2026-12-24 - Expert PR reviewers: conhost, mux, rusty-tokio

- **Added:** Claude subagents and Codex twins for conhost, mux and rusty-tokio under `.claude/agents/` and `docs/agents/reviewers/`, copied by `python3 -m sync` (Expert-Agents `25037fb`); the already installed reviewers and guard hook match that commit.
- **Known limitations:** each is a caveated, author-run archive; they never replace CI, D4, owner confirmation or the merge queue.

---
category: Added
changelog: Add the rusty-tokio and bbp-swf developer agents with their paired read-only reviewers, synced from Expert-Agents.
---
## 2026-12-22 - Sync rusty-tokio and bbp-swf developer agents and reviewers

- **Added:** `.claude/agents/{rusty-tokio,bbp-swf}-{developer,expert}.md`, their Codex copies under `docs/agents/`, and the reviewers' read-only guard hook, copied by `python3 -m sync <name> --developer` from Rusty-Mill/Expert-Agents. A developer is installed with the reviewer it self-reviews against.
- **Known limitations:** copies are never edited here; changes go back to Expert-Agents. Both reviewer reports are author-run archives (caveats in the PR body), published with `--allow-caveat`. Developers open PRs for review and never queue or merge.

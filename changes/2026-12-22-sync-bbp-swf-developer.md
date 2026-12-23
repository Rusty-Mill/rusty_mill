---
category: Added
changelog: Add the bbp-swf developer agent, synced from Expert-Agents.
---
## 2026-12-22 - Sync the bbp-swf developer agent

- **Added:** `.claude/agents/bbp-swf-developer.md` and its Codex copy under `docs/agents/developers/`, copied by `python3 -m sync bbp-swf --developer` from Rusty-Mill/Expert-Agents. It self-reviews against the `bbp-swf-expert` reviewer and the read-only guard hook, which arrive in #2571.
- **Known limitations:** copies are never edited here; changes go back to Expert-Agents. The developer opens PRs for review and never queues or merges.

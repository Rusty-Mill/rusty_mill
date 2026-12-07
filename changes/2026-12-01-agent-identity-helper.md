---
category: Added
changelog: Add a PowerShell helper that mints a 1-hour GitHub App token and git identity for one agent.
---
## 2026-12-01 - Use-AgentIdentity helper

- **Added:** `docs/agents/Use-AgentIdentity.ps1` signs an App JWT from the agent's local credentials, mints a repo-scoped installation token, and sets `GH_TOKEN` and the git author for the shell.
- **Known limitations:** untested against live GitHub; the local `apps.json` format (slug to Client ID) is assumed; hosted agents cannot use it.

---
category: Added
changelog: The GUI session switcher can list other hosts in groups, with a down-host row and Connecting and Reconnecting states (C58 slice 3a).
---
## 2026-12-07 - GUI switcher host groups

- **Added:** `Session.hosts` and the switcher rows for other hosts (header with rule, sessions, "No sessions", "Can't reach {host}" with Retry, "Sign in again"), plus `Source::switch_on` and `Source::retry_host` (default no-ops). Gui-design D126.
- **Known limitations:** nothing fills `hosts` yet; the hub (3b) and switching across hosts (3c) follow, so a window looks the same until then.

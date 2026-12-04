---
category: Added
changelog: rusty-mux-ctl list --all-hosts lists every saved or declared host's entities side by side, a down host shown as unreachable (C58, card #687).
---
## 2026-11-30 - Hub: `rusty-mux-ctl list --all-hosts` (C58, card #687)

- **Added:** `list --all-hosts` asks each host of the hosts file and the config in parallel (10 s each) and prints every entity led by its host; a host that does not answer is one `unreachable` line and the rest still list. `--json` prints one object per host. Exit is the first non-zero host code. No wire change, no new dependency.
- **Known limitations:** the GUI switcher grouped by host is the next slice; the local default server is listed only once it is a saved host.

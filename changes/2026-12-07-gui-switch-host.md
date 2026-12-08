---
category: Added
changelog: Picking a session of another host in the GUI switcher re-points the window at that host, and back (C58 slice 3c).
---
## 2026-12-07 - GUI switches between hosts

- **Added:** picking a session listed under another host in the switcher attaches the window to that host's session and re-points it there; this machine's server is listed too, so the window can go back (gui-design D128). A host that can't be reached or attached shows a notice and the window stays.
- **Tests:** reaching and attaching for a pick (`reattach`, split out of `switch_on`) against real servers: another host's session, the window's own host, an unknown host or block, a stale pick, and a pick of no listed host.
- **Known limitations:** a host is reached again on each pick (no connection is kept for hosts not shown); ssh hosts are Unix only, as for `rusty-mux-ctl`.

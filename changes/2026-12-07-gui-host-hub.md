---
category: Added
changelog: The GUI asks each saved host for its sessions when the session switcher opens, off the window's event loop and bounded per host (C58 slice 3b).
---
## 2026-12-07 - GUI host hub

- **Added:** `rusty_mux_gui::hub` and `dialer`: while the switcher is open each saved or declared host is asked for its sessions on its own thread, 10 s at most, and listed in its group (gui-design D127). A stalled host shows as down without holding up the others; a late answer cannot overwrite a newer Retry or a closed switcher. `Source::switcher` tells a source when the switcher opens or closes, and `Remote::hosts` pushes the groups to the window.
- **Known limitations:** picking a session of another host does nothing yet (3c); a host that rejects the token shows as down, not "rejected" (Q97).

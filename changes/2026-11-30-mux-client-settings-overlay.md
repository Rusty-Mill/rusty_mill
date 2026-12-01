---
category: Added
changelog: rusty_mux client settings overlay (C59): overlay.json beside config.json is laid over it, and ctl config set/reset/overlay edit it without touching the user's file.
---
## 2026-11-30 - rusty_mux client settings overlay (C59, card #688)

- **Added:** `overlay.json` beside the config file (or `$RUSTY_MUX_OVERLAY`) holds settings a client changed. ctl and the server's `server` section read it over the file; `rusty-mux-ctl config overlay`, `config set KEY JSON` and `config reset [KEY]` edit it, and `config list` marks overlaid keys. The user's config file is never written.
- **Known limitations:** No GUI page writes the overlay yet; the rusty_term settings page still saves its own file.

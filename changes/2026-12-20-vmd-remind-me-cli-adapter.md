---
category: Added
changelog: rusty_vmd_remind_me fetches a project's ADR export by running the rusty-remind-me CLI, for sync_adr.
---
## 2026-12-20 - rusty_vmd_remind_me: CLI adapter for the ADR reports (card #1883)

- **Added:** `cli_fetch(bin, scratch)`, the fetch for `rusty_vmd::sync_adr`. It runs `rusty-remind-me export --template adr --project P --out <fresh dir>`, reads the `.md` files, removes the directory and returns the export's JSON list. A non-zero exit becomes `Error::Source` with the start of stderr, so `sync_adr` serves the last snapshot as stale.
- **Known limitations:** same machine as the remind-me database only. No daemon HTTP route (Nano, 2026-12-20: CLI route). Tests run a stand-in script and are Unix only.

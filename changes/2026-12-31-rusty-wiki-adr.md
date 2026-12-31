---
category: Added
changelog: rusty_wiki mount --adr shows a project's remind-me ADRs read-only under reports/adr/.
---
## 2026-12-31 - rusty_wiki: show a project's ADRs in the mount

- **Added:** `mount --adr <project> --remind-me <program> [--adr-every <seconds>]` (card #2057). Each project's last whole export is kept beside the store.
- **Known limitations:** `export` does not write the ADRs out.

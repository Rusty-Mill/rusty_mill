---
category: Added
changelog: rusty_vmd serves remind-me's ADR export as read-only reports under reports/adr/<project>/, readable offline from the last snapshot.
---
## 2026-12-20 - rusty_vmd: remind-me ADR reports (card #1883)

- **Added:** `AdrBundle` (a `Source` named `remind_me` over the JSON list that `export --template adr` returns) and `sync_adr`, which refreshes `reports/adr/<project>/<file>` from it. Each report is the sealed export file byte for byte. No I/O in the crate: the caller passes the fetch.
- **Added:** when remind-me cannot be read or the export is malformed, `sync_adr` leaves the snapshots alone and returns `Sync::Stale { observed_at }`; with no snapshot it returns the error.
- **Known limitations:** no HTTP adapter yet (the caller supplies the fetch; no remind-me HTTP endpoint for the bundle exists). A file removed upstream keeps its last snapshot, since reports cannot be deleted. The Linux mount is #1590.

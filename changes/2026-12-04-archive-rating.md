---
category: Added
changelog: rusty_mux rates an archived agent run good or bad after dismiss (`archive-label`, ArchiveLabel 0x38, Features bit 63; card #1570).
---
## 2026-12-04 - Rate archived agent runs good or bad

- **Added:** `ArchiveLabel` (type 0x38) behind `Features::ARCHIVE_LABEL` (bit 63, the last of the word) and the catalog method `archive-label id=… rating=good|bad|none` (card #1570; Nano chose a sidecar file on 2026-12-04, rusty_term D451; details D454–D458). The rating is kept in an owner-only `<id>.label` beside the record, replaced through a temporary file; the record is never rewritten. `none` clears it. Access as `archive-show`; a sensitive record may be rated.
- **Changed:** for a client granted `ARCHIVE_LABEL`, `archive-list` rows gain a 7th column `RATING` and `archive-show` a `rating:` header line (never stored in the record). Other clients read exactly what they did.
- **Known limitations:** the next new feature needs a wider feature word (Q120). The GUI does not show or set ratings yet, and `archive-export` does not carry them yet (D459, follow-up once #2102 and this land).

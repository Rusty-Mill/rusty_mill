---
category: Added
changelog: Mill Board UI gets a search box (number, words, tag:, by:, in:) that narrows the board, archive and roadmap.
---
## 2026-12-04 - Mill Board search box

- **Added:** a search box beside the date filter. Space-separated terms all must match: `#12` (card number only), plain words (title, tags; a bare `12` also matches the number), `tag:x`, `by:agent` (claim holder), `in:column` (id or label). It narrows the board, archive and roadmap (timeline and lanes) and is kept in the address as `?q=` (card #1682; `tests/ui/search.mjs`).
- **Known limitations:** metrics are the server's and are not filtered; the board reads card summaries, so descriptions are not searched.

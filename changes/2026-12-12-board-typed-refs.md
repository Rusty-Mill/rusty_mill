---
category: Added
changelog: Mill Board card_get returns every pointer a card holds as one typed `refs` list (card #1781).
---
## 2026-12-12 - Mill Board typed reference grammar and refs view

- **Added:** `refs` module: one grammar (`card:`, `pr:`, `D`/`Q`, `file:`, `artifact:`, `doc:`, `url:`, `codex:`, `run:`, with `@rev` or `@latest` pins) and `card_get` returns parent, deps, related, evidence, executions and log refs as one `refs` list. Nothing is stored; no migration. Linked cards are listed without a lookup so a card read adds no store reads.
- **Known limitations:** no live PR or document lookup yet; the `Versions` port has no adapter until slice 2 (#1782).

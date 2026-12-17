---
category: Security
changelog: Add an inert private exact-operation owner authorization lifecycle with signed monotonic receipts.
---
## 2026-12-15 - Private owner authorization lifecycle

- **Security:** Add a private authenticated owner allow/revoke/regrant model, one canonical signed journal with versioned effective coverage, and an injected binding to the existing AuthorityBoundary. Reuse Board identity, receipt primitives and private atomic persistence; keep the existing evaluator and decision ledger.
- **Known limitations:** Implementation and offline fixtures only. No production caller, endpoint, integration, key setup, schema migration or activation. Independent exact-head review and ordinary required CI remain gates. Original intent and base-advance evidence remain separate existing requirements; recovery requires retained independent floors and a trusted private directory.

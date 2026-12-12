---
category: Added
changelog: Mill Board board_reconcile lists where the board and its owners disagree, and posts one deduplicated comment per stale card (card #1783).
---
## 2026-12-12 - Mill Board reconciler

- **Added:** `board_reconcile`: over the open cards the caller may read, a plain-words report of a merged PR with the card still open (from the merge watch, keeping its marker, evidence and mention distinction: only a marker reads as a completion claim), a superseded decision a card cites, a document pinned at an old revision, and a pointer that cannot be found. With `comment: true` (needs `triage`) it posts one comment per card whose findings changed since its last reconciler comment (fingerprinted, never repeated while unchanged). Persistent comments carry no repository fact the card does not already hold (a PR found by marker or mention is named only in the on-demand report). It writes nothing else and never closes a card (ADR-0008).
- **Known limitations:** run on demand, not yet on a schedule; the pinned-document check fires only once pinned refs exist and a `Versions` adapter is wired; with no remind-me configured every log ref reads as unreachable.

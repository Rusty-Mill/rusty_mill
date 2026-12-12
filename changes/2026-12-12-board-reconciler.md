---
category: Added
changelog: Mill Board board_reconcile reports, to a caller who may read the cards, where the board and its owners disagree (card #1783). Report only: nothing is stored on a card.
---
## 2026-12-12 - Mill Board reconciler

- **Added:** `board_reconcile`: over the open cards the caller may read, a plain-words report of a merged PR with the card still open (from the merge watch, keeping its marker, evidence and mention distinction: only a marker reads as a completion claim), a superseded decision a card cites, a document pinned at an old revision, and a pointer that cannot be found. It is a read and writes nothing, and never closes a card (ADR-0008): every finding rests on a fact resolved outside the card, so none is persisted where a later reader (after a project move or a repository association change) might see it. Per-card stale comments need a design that derives them from card-visible data only; left open on card #1783.
- **Known limitations:** run on demand, not yet on a schedule; the pinned-document check fires only once pinned refs exist and a `Versions` adapter is wired; with no remind-me configured every log ref reads as unreachable.

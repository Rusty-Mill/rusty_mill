---
category: Added
changelog: Mill Board board_stale posts one stale note per idle work or blocked card, built from the card's own fields only (card #1783).
---
## 2026-12-13 - Mill Board stale comments

- **Added:** `board_stale` (needs Triage): on each open card the caller may work in that has sat in a work or Blocked column for 7 days with no change, it posts one comment saying so. The note uses only what the card itself shows (column, claim, state line, idle days), so a project move or association change cannot expose anything through it. Never repeated while its newest comment is still the note; a later quiet spell after a reply gets one more. It checks again inside the commit, so overlapping runs post once, and never moves or closes a card.
- **Unchanged:** `board_reconcile` stays a scoped read; its findings rest on outside facts and are still never stored.
- **Known limitations:** run on demand, not on a schedule; the 7-day threshold is fixed.

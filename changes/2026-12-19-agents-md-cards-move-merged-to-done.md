---
category: Changed
changelog: **AGENTS.md: agents finish merged cards.** An agent that finds an open card whose acceptance items are all covered by merged PRs records them as evidence and moves the card to Done, instead of reporting a candidate and waiting for a person.
---
## 2026-12-19 - AGENTS.md: agents finish merged cards

- **Changed:** "Cards: finality and citing" no longer holds Done back for a person's instruction. An agent with `close` records each merged PR as evidence, checks every acceptance item against those PRs, comments what they cover and moves the card to Done with `card_move`. An uncovered item keeps the card open. Mentions, partial work and unmerged PRs never close a card. Earlier PRs of a multi-PR card say `Refs card #N`; only the last says `Closes card #N`. A refused move is quoted verbatim with whether the limit is the board's or a written rule.
- **Why:** agents stopped at about five cards and reported they could not close the rest. The board gives the builder role `close` and auto_close fires only on a `Closes` marker, so merged cards without one sat open until Nano closed them by hand.
- **Known limitations:** `card_close` still refuses claimed cards; `card_move` is the route. ADR-0008 and the hold and gate rules are unchanged.

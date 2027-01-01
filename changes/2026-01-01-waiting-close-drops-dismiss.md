---
category: Fixed
changelog: Closing the "waiting on you" tab no longer lets an old Dismiss confirm come back over a fresh pane, and reopening always reads again.
---
## 2027-01-01 - Closing the waiting tab forgets an unsent Dismiss

- **Fixed:** `WaitingHost::close` now abandons a Dismiss that has sent nothing (waiting on `board_whoami` or `card_get`, or with the confirm up), so a late reply cannot raise "Dismiss #N?" over a fresh pane, and abandons a read still in flight, so reopening asks again instead of skipping its read (card #2015). A move already sent stays tracked and still reports its result. The move stays `rev`-fenced.
- **Known limitations:** not run in a window or against a live board.

---
category: Added
changelog: Board inventory paging check for the waiting-on-you sweep planner (card #1870 slice 2a); offline, not activated.
---
## 2026-12-28 - Waiting sweep: Board inventory completeness

- **Added:** `drain()` in `docs/projects/waiting/sweep_plan.py`, an offline adapter that follows Board `next_cursor` to the end; a failed or malformed page, a repeated cursor or the page cap marks the listing incomplete. The planner takes `inventory.waiting` and `inventory.others`: an incomplete or missing waiting inventory files nothing and skips duplicate repair; cross-project coverage is reported on its own and never blocks filing. 29 new tests (page-two owned card, page-two failure, repeated cursor, cap, a page without or with a blank `next_cursor`, unusable or conflicting ids, summary-only and creator-less owned cards); report-only cross-project cards come in their own `others` list, and the routine prompt now pages the Board listings and passes raw cards, which `normalize_card` turns into open or done from the stored `column`, `done_ms` and `closed`.
- **Known limitations:** nothing is activated: no routine, no real Board claims or writes, no credential. The dedicated credential's Board profile page size is still unverified; that and a live dry run remain for the rest of slice 2.

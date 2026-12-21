---
category: Fixed
changelog: Mill Board's Decisions tab no longer fails when one linked BBP task is unknown to the host.
---
## 2026-12-20 - Inbox: one unknown BBP task no longer hides every decision

- **Fixed:** `inbox_list` failed with `bbp: UnknownTask` when a card linked a task the host lacks (card #1817). The board now retries per task, skips the unknown one and returns every other escalation.
- **Added:** read-only `inbox_gaps` names each skipped task with its card; the Decisions tab shows a line for them.
- **Known limitations:** there is still no operation to remove a card's execution link.

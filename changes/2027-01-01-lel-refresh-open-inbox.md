---
category: Fixed
changelog: R now refreshes an open Let Em Loose inbox.
---
## 2027-01-01 - R refreshes an open Let Em Loose inbox

- **Fixed:** `LelHost::key` dropped the Refresh key, so an open inbox could only be re-read by closing and reopening the tab. It now maps R to the tab's existing read, which is ignored while a call or preview is pending (card #2017, D1297).
- **Known limitations:** the open inbox still does not poll.

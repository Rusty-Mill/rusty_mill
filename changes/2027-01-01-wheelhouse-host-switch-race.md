---
category: Fixed
changelog: Wheelhouse no longer leaks the old host's events thread when switching hosts, and an older host pick can no longer replace a newer one.
---
## 2027-01-01 - Wheelhouse host switch: no leaked thread, no stale pick

- **Fixed:** switching away from a host whose link is down now wakes and ends its events thread (its own `asks` sender kept the channel open, so it parked forever with its state and tunnel).
- **Fixed:** the pick-serial check and the install of the new state are one step under the cell lock, so a pick that went stale after its last check is not installed over a newer one.

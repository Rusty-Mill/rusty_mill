---
category: Fixed
changelog: Wheelhouse no longer leaks the old host's events thread when switching hosts, and an older host pick can no longer replace a newer one.
---
## 2027-01-01 - Wheelhouse host switch: no leaked thread, no stale pick

- **Fixed:** switching away from a host whose link is down now wakes and ends its events thread (its own `asks` sender kept the channel open, so it parked forever with its state and tunnel).
- **Fixed:** a pick begins, and its install and window events (retire, host, layout, focus, follow) or failure notice run, only under the cell lock and only while it is still the newest pick, so an older pick's success or failure never lands after a newer one.

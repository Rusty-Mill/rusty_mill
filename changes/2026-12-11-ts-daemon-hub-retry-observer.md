---
category: Fixed
changelog: ts-daemon's two "dropped node stops retrying" tests no longer fail with AddrInUse when rebinding a dead hub's port.
---
## 2026-12-11 - ts-daemon hub retry tests own their endpoint

- **Fixed:** the tests rebound the killed hub's port to watch for retries and
  sometimes lost the bind in CI. They now put a loopback observer the test owns
  in front of the hub, for both drop orderings, and check that the observer
  sees a deliberate connection. Test-only; #2323.

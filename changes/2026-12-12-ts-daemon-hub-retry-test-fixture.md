---
category: Fixed
changelog: ts-daemon hub retry tests no longer rebind a dead hub's port, so they cannot fail with AddrInUse (#2323).
---
## 2026-12-12 - ts-daemon hub retry tests: test-owned relay instead of a rebind (#2323)

- **Fixed:** `a_dropped_node_stops_retrying_when_its_hub_dies` and `a_node_dropped_while_retrying_stops_retrying` joined the node straight to the hub, then tried to bind the dead hub's address to catch retries. That bind could fail with `AddrInUse` before the assertion ran. The node now joins through a test-owned TCP relay that holds its own port for the whole test; once the hub is killed, any connection to the relay counts as a retry. Both drop orderings and the "nothing retries" assertions are unchanged.
- **Added:** `the_tripwire_forwards_before_the_cut_and_counts_after_it` checks the relay forwards before the cut and counts after it. The hub-first test now waits (30 s deadline) until the live node is seen retrying, then drops it and requires the count to stop. The relay has a bounded stop and join and fails the test if it dies early. Test-only: no daemon or runtime code, timeouts, dependencies or workflows change.

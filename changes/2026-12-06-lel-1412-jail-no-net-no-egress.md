---
category: Security
changelog: `lel-jail` without `net` gives the agent no network: its own namespace with a loopback that leads nowhere.
---
## 2026-12-06 - lel-jail: no `net`, no network

- **Security:** `lel-jail` now always puts the agent in its own network namespace (Let Em Loose #1412 S4, D322 item 6). Without `jail.json` `net`, that namespace has only an up loopback that leads nowhere: no internet and no host loopback. Before, a jail without `net` kept the host's network (v0 egress, D107). With `net`, nothing changes: the jail's one port still leads to the gateway.
- **Tests:** the jail acceptance test now checks that every namespace, the network included, is the jail's own, and that an outbound connect gets `NetworkUnreachable`.
- **Known limitations:** It ships in the same PR as the S4 orch change, which always writes `net`, so no builder runs between the two. Any other `jail.json` without `net` loses network access.

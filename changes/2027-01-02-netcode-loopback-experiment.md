---
category: Added
changelog: First netcode experiment (example in rb_env plus a research note): a server and a predicting client in one process with delay and jitter, measuring prediction error and reconciliation jumps (card #217).
---
## 2027-01-02 - Netcode loopback experiment

- **Added:** `rb_env/examples/netcode_loopback.rs` (harness and seven determinism, closed-loop and reordering tests) and `rusty_bullet/docs/research/NETCODE-LOOPBACK-EXPERIMENT.md` with the latency and jitter tables.
- **Known limitations:** naive reconciliation (stale snapshots applied); one car and one ball, scripted inputs, symmetric latency, no loss; frame-only snapshots. The tests were written with the harness, not red first.

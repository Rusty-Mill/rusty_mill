---
category: Added
changelog: lel_e2e: a jailed toy agent reaches its tools only through the gateway, with the token orch minted for it (Let Em Loose #1382 slice 4b).
---
## 2026-12-05 - a jailed agent reaches its tools only through the gateway

- **Added:** `lel_e2e`'s `jailed_agent` suite. The real `lel-jail` launches a toy agent with orch's token in the `token` slot and `net` pointing at the real gateway. From inside the jail the agent lists and calls its lens tools through its one loopback port. The lens still denies `sandbox_rm`, and a session without a token gets a 401. A direct connection to the gateway's own address is refused, and the internet is unreachable. When the session ends, orch's guard revokes the token and the gateway refuses it.
- **Changed:** the 4a gateway fixture moved into `tests/support/` so both suites share it. CI's orch BBP acceptance job runs the suite under its provisioned cgroup, where it can't skip.
- **Known limitations:** Linux only. It skips without a writable cgroup2 directory or the `lel-jail` binary, except under `LEL_TEST_CGROUP`. Witness digests on the claim are slice 5.

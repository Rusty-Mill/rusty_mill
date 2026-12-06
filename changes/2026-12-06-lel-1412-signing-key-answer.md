---
category: Changed
changelog: Let Em Loose #1412 records Nano's yes to making orch's token signing key on BaileyAi (D362 item 8, Q90).
---
## 2026-12-06 - Let Em Loose #1412: signing-key answer recorded

- **Changed:** DECISIONS.md D362 item 8 (`lel:1412:signing-key`): Nano approved the orch signing key and gateway JWKS host write on BaileyAi; Q90 resolved. D362 item 9 records the gateway rollout on BaileyAi (2026-12-06, builder orch state `~/lel-1412/orch-state`, kid `orch-20261206`). Q85 notes that S4's switch-over still waits on D362 item 6 (ii) and (iii): S4 PR #2141 merged with lel-jail PR #2142 and deployed from a recorded `main` sha, then a first real builder run through the gateway with no 401, recorded in D362.
- **Known limitations:** decision record only; the install itself was done by hand on BaileyAi, not by this change.

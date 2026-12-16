---
category: Fixed
changelog: Make SkillOpt provider loopback test fixtures consume complete requests and bound their lifecycle.
---
## 2026-12-16 - SkillOpt loopback fixture lifecycle

- **Fixed:** Share a test-only HTTP fixture for the three provider oversized-response regressions and Azure request capture tests. Read the complete declared request before replying, wait for the client to close, and surface bounded I/O and task failures.
- **Known limitations:** The suspected relationship to Windows connection resets is not proven; production provider behavior and size-limit assertions are unchanged.

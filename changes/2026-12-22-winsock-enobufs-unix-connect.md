---
category: Fixed
changelog: Windows AF_UNIX connect retries on Winsock 10055 (WSAENOBUFS) so bursts of concurrent connects no longer fail.
---
## 2026-12-22 - Retry AF_UNIX connect on WSAENOBUFS (card #1468)

- **Fixed:** `platform-windows` `unix_connect` retries on a fresh socket, up to 32 times at 50 ms, when Winsock returns 10055. This was the cause of the `many_concurrent_unix_connections` flake in `rusty_tokio` (about 6 of 10 Windows runs).
- **Known limitations:** the retry contract is covered by deterministic unit tests (transient then success, exhaustion, other errors, socket drop); the concurrency flake itself is unverified on Windows until windows-latest runs. Other errors, and 10055 after the budget, are returned unchanged.

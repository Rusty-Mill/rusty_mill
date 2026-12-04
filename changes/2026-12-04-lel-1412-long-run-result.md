---
category: Added
changelog: Recorded the #1412 live run longer than 4 hours. The gateway's keyFile reload works live; the host login refreshed only after it expired, so builders still don't switch over.
---
## 2026-12-04 - Let Em Loose #1412: live run longer than 4 hours

- **Added:** the result of the one approved live-token run longer than 4 hours. 66 of 68 probes passed over 11 hours. When the login expired, the credentials file was rewritten about 17 minutes later, and the gateway picked up the new token with no restart. Q85 is updated with the result and the options.
- **Known limitations:** nothing refreshes the login before it expires, so about 16 minutes of 401s follow each expiry. The process that refreshed it is not identified. Builders don't switch to the gateway until Nano answers Q85.

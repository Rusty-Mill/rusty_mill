---
category: Added
changelog: Recorded the #1412 live run longer than 4 hours. The gateway's keyFile reload works live; in this run the host login changed only after it expired, so builders still don't switch over.
---
## 2026-12-04 - Let Em Loose #1412: live run longer than 4 hours

- **Added:** the result of the one approved live-token run longer than 4 hours. 66 of 68 probes passed over 11 hours. In this run the credentials file changed about 17 minutes after the login's recorded expiry, and the gateway picked up the new token with no restart. Q85 is updated with the result and the options.
- **Known limitations:** nothing refreshed the login before it expired, and 401s were seen between expiry and the file change. One run doesn't show whether that recurs at every expiry or how long it lasts. The process that refreshed it is not identified. Builders don't switch to the gateway until Nano answers Q85.

---
category: Changed
changelog: The builder witness acceptance cases now require a sealed call log with the gateway's exact count, so a broken or unsealed log cannot pass them (#1382 stage A follow-up).
---
## 2026-12-20 - witness e2e: sealed count
Follow-up to the real-gateway witness e2e (#2494): the quiet cases assert ` sealed, count N, head ` and the over case asserts count 3, instead of the shared `witness: call-log session` prefix, which also matches unsealed, broken and unreadable notes. Adds the rusty_orch RELEASE_NOTES and CHANGELOG entries. Test and docs only.

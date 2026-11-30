---
category: Added
changelog: "bbp: `open --base REF --baseline-skip P1,P2*` leaves red-by-design seed profiles out of the base run (#1456 slice 5a)."
---
## 2026-11-30 - bbp open --baseline-skip

- **Added:** `bbp open --mode claims --base REF --baseline-skip PATTERNS` (approved in D295). Each comma-separated pattern (a trailing `*` is a name prefix) must match a profile; each skipped profile must pass only protected test paths as arguments; `suite:base` never skips; something must still run; without `--base` it is refused. The skipped names, sorted, are stored in the baseline report's new `skipped` field, so they are covered by `baseline_digest`. The frozen profile set keeps every profile.
- **Compatibility:** `skipped` is not written when empty, so existing baseline files and their digests are unchanged.

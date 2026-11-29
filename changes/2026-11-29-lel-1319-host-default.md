---
category: Fixed
changelog: The #1319 tree generation script's host check now defaults to `ai`, BaileyAi's short hostname.
---
## 2026-11-29 - LEL #1319 host default

- **Fixed:** `1319-generate-tree.sh` refused to run on BaileyAi because its `hostname -s` is `ai`, not `baileyai`. `LEL_HOST` now defaults to `ai`.

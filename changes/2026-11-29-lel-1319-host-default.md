---
category: Fixed
changelog: The #1319 tree generation script defaults its host check to `ai` and finds the disk model under LVM; the BaileyAi run's digests and hardware facts are recorded.
---
## 2026-11-29 - LEL #1319 host default, disk model and run result

- **Fixed:** `1319-generate-tree.sh` refused to run on BaileyAi because its `hostname -s` is `ai`, not `baileyai`. `LEL_HOST` now defaults to `ai`.
- **Fixed:** the report's `data_disk` line was blank on an LVM, dm-crypt or partition source, because only the physical disk has a model. The script now walks down to the disk(s) under the mount and prints `model=… size=… rota=… tran=…`, with `unknown` for any fact lsblk cannot give; a failing lsblk no longer matters to the run. Tests stub an LVM chain, no physical disk, and a failing lsblk.
- **Added:** the runbook's Result section records the 2026-11-29 BaileyAi run: hardware facts and both manifest digests (`7522db88…` for the 1/10 slice, `4bb65c37…` for the full tree).

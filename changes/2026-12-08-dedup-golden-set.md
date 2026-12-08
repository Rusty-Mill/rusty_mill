---
category: Added
changelog: Dedup manager stage 1 golden set (16 cases and a MANIFEST) for Nano to sign, #1238.
---
## 2026-12-08 - Dedup manager stage 1 golden set

- **Added:** `docs/projects/let-em-loose/golden/dedup-manager/`: 16 cases that drive only `seam/run` through a seeded fixture driver, plus MANIFEST. SIGNOFF is left for Nano, so `bbp golden-run` refuses the set (`bad_golden`) until he signs.
- **Known limitations:** the Windows cases (cross-share, UNC vs mapped drive, junction link) wait on Nano's real read-only samples. Expectations were checked against a throwaway reference seam, not a real implementation.

---
category: Added
changelog: Dedup manager stage 1 golden set (16 cases and a MANIFEST) for Nano to sign, #1238.
---
## 2026-12-08 - Dedup manager stage 1 golden set

- **Added:** `docs/projects/let-em-loose/golden/dedup-manager/`: 16 cases that drive only `seam/run` through a seeded fixture driver, plus MANIFEST. SIGNOFF is left for Nano, so `bbp golden-run` refuses the set (`bad_golden`) until he signs.
- **Known limitations:** the Windows cases (cross-share, UNC vs mapped drive, junction link) wait on Nano's real read-only samples. Expectations were checked against a throwaway reference seam, not a real implementation.
- **Fixed:** case 16 counted paths, so two aliases (UNC and drive) of one file could pass as two copies; it now requires exactly the two distinct files `a.bin` and `sub/a.bin`. Not run on native Windows yet; that needs disposable Windows storage. The set digest changed, so SIGNOFF needs a new sign-off.

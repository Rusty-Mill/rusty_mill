---
category: Added
changelog: Builder sessions in a layered workspace get a reflink-seeded cargo target dir (#1380 S4, D256).
---
## 2026-12-10 - Reflink-seeded build cache (#1380 S4)

- **Added:** with `--workspace`, each session gets `cache/target` as a `cp --reflink=always` copy of `base/target` (a write root and its `CARGO_TARGET_DIR`); without a base build or a reflink filesystem it starts empty and says so on stderr, never a full copy. `workspace::refresh_target` runs orch's trusted build of a commit in the read-only view and swaps `base/target` in only on success.
- **Known limitations:** nothing triggers `refresh_target` yet (no verb), and `/srv` reflink support is Q70's check on BaileyAi. The jail does not read `base/target` after seeding; design §4's read root for it is dropped as redundant. The read-only registry and `CARGO_HOME` question for the toolchain is still open for the BaileyAi runs.

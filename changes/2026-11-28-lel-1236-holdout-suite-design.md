---
category: Added
changelog: Let Em Loose #1236 design for the dedup stage-1 holdout suite and protected test paths, with D261 to D267 and D273.
---
## 2026-11-28 - Let Em Loose #1236 holdout suite design

- **Added:** `docs/projects/let-em-loose/1236-holdout-suite-design.md`, the design for the dedup stage-1 holdout suite (test seam, toolchain, holdout model, profiles, leak review, freezing, protected globs), and DECISIONS D261 (leak review by a local non-builder model) D262 (the suite freezes at `bbp open`), D263 (Rust stable, pinned), D264 (gpt-oss-120b writes the suite) and D265 (the test seam is a CLI line in a new intent version), D266, D267 and D273 (repo replaced, label 0.1.1-stage1, design approved), plus the approved intent text and repo re-create prompt in `1236/`.
- **Known limitations:** design only. The suite is not generated or frozen yet; that follows in a stacked PR and on BaileyAi.

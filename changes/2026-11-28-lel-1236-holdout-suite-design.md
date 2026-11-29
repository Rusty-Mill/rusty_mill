---
category: Added
changelog: Let Em Loose #1236 design for the dedup stage-1 holdout suite and protected test paths, with D261 to D265.
---
## 2026-11-28 - Let Em Loose #1236 holdout suite design

- **Added:** `docs/projects/let-em-loose/1236-holdout-suite-design.md`, the design for the dedup stage-1 holdout suite (test seam, toolchain, holdout model, profiles, leak review, freezing, protected globs), and DECISIONS D261 (leak review by a local non-builder model) D262 (the suite freezes at `bbp open`), D263 (Rust stable, pinned), D264 (gpt-oss-120b writes the suite) and D265 (the test seam is a CLI line in a new intent version), plus the intent draft in `1236/`.
- **Known limitations:** design only. Nano still has to approve the intent 0.1.1-stage1 text, its label and how it lands in the repo; nothing is generated or frozen.

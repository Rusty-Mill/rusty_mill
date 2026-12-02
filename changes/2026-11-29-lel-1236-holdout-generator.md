---
category: Added
changelog: Let Em Loose #1236 holdout suite generator (gpt-oss author, Qwen leak review) with its frozen prompts and tests.
---
## 2026-11-29 - Let Em Loose #1236 holdout suite generator

- **Added:** `docs/projects/let-em-loose/1236/holdout_gen.py` and its frozen author and review prompts. On BaileyAi it has gpt-oss-120b write the four holdout scripts from INTENT.md alone (D264), has Qwen flag implementation hints by category (D261), loops until the suite is clean, and writes the suite and its holdout profile set. Stdout never shows test text. Unit tests are in `holdout_gen_test.py`.
- **Known limitations:** not run against the real models yet. The profile set's Rust toolchain and dependency-mirror read roots are passed in by flag, because the mirror's contents are still open under #1318.

---
category: Fixed
changelog: The #1320 stage-1 run scripts and inputs are committed under docs/projects/let-em-loose with the cost summary, call watcher and resume-once bugs fixed.
---
## 2026-12-15 - Commit the #1320 stage-1 run scripts and profiles (#1806)

- **Added:** `1320-stage1-run.sh`, `1320-stage1-resume.sh`, `dry-freeze-1320b.sh` and the run inputs (`1320/`: holdout and build profiles, roster, builder policy, lens config and lens prompts, README, CHANGELOG), copied from the BaileyAi drafts (D94).
- **Fixed:** the builder-cost summary ended the script when no builder had run; the call watcher kept polling a finished lens run (a zombie passes `kill -0`); the resume script refused every run after the first. Shared stop rules now live in `1320-stage1-lib.sh`, covered by the offline `1320-stage1-lib.test.sh`.
- **Fixed (review):** lens.json `ceilings.task_calls` is 150 (was 250) so orch's call meter enforces the advertised stop inside a run; resume checks the stop rules before every builder launch; duplicate claim ids and an existing builder row are refused before any output file opens.
- **Known limitations:** no paid or model call was made; the scripts were not run. A resume re-writes the read-back files (`card-after.json`, `verify-after.txt`, `inbox.json`).

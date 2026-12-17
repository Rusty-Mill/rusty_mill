# Draft changelog

## 2026-12-13: after the $0 rehearsal (1320-stage1-run.sh only)
Previous copy: 1320-stage1-run.sh.before-rehearsal

1. Claim listing. `claims_delta '{"after":0}'` with no domains returned no claims, so there would be
   nothing to pick. Now: `bbp why` on claims 1..rev, keeping those that answer the question
   (writes out/claims.jsonl).
2. Builder that stores no candidate. The build runner ran first and exits 1 with nothing pending,
   which ends the script under `set -e`. The candidate check now comes before the runner.
3. Builder session logs were saved for the first claim only. Now for every claim.

No change to the holdout profiles, profiles.json, roster.json, builder.toml, lens.json or lenses/.
Holdout digest stays dfa3007ff417ccca46eeeff57a0e49934b048c8dd8ccca3bbc14718cf34fd9d1.

## 2026-12-13: the real run stopped after the design lens run
Run script as launched: 1320-stage1-run.sh.as-run-20261214

4. `shadow()` exited the script (pipefail, no builder rows yet). Fixed; stop rules tested on a copy of the output.
5. New 1320-stage1-resume.sh: resumes at step 5 on the same task, builds only Open claims. Tested end to end on a
   copy of the store with claims 2 and 3 reopened and a stand-in for rusty_orch (no model). Against the real store
   it passes pre-flight and refuses the two claims while they are Dropped.

## 2026-12-15: committed to the repo (#1806, D94)
Scripts one level up, inputs here. Shared stop rules moved to `1320-stage1-lib.sh`; offline test `1320-stage1-lib.test.sh`.

6. `shadow()` with no builder rows: fixed in the lib and covered by the test.
7. The call watcher polled with `kill -0`, which succeeds on a finished child that has not been waited for, so it
   kept going after the lens run ended. It now tests the process state (`ps -o stat=`).
8. `1320-stage1-resume.sh` resumes any number of times: the "a builder already ran" guard is gone; a claim that
   already has `row-<id>.json` is refused instead. A repeated lens run label gets `.2`, `.3` so no output is overwritten.

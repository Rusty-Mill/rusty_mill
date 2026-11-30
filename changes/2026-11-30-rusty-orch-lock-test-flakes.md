---
category: Fixed
changelog: rusty_orch lib tests no longer fail when a forked child briefly holds a lock a test just dropped (#1562).
---
## 2026-11-30 - rusty_orch lock tests stop flaking on many-core hosts

- **Fixed:** the builder store, lens bbp, consolidate and maintenance lock tests that take a
  lock again straight after dropping it now retry for up to two seconds.
  A child process another test forks shares the lock's open file until it
  execs, so on BaileyAi (32 cores) 19 of 20 parallel runs failed 1 to 3
  tests, while every run passed with `--test-threads=1`. The retry helper
  moved from the lens record tests to `test_lock` so all sites share it.
- **Known limitations:** test-only. Production lock behaviour is unchanged;
  `consolidate` runs single-threaded, so it does not hit this race.

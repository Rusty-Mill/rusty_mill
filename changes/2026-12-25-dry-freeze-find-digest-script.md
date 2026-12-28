---
category: Fixed
changelog: Let Em Loose dry-freeze.sh finds golden-digest.sh when run by a relative path.
---
## 2026-12-25 - dry-freeze.sh finds golden-digest.sh after its cd /

- **Fixed:** `docs/projects/let-em-loose/1236/dry-freeze.sh` changed to `/` for orch-runner before locating `golden-digest.sh`, so a relative invocation failed with "No such file". It now resolves its own real directory (symlinks followed, as `readlink -f` did before) first, and stops with a message if `golden-digest.sh` is not beside it; `dry-freeze-path-test.sh` covers absolute, relative, symlink and missing cases offline.
- **Known limitations:** none beyond those of the golden digest (it is not a snapshot; run it while nothing writes the holdout root).

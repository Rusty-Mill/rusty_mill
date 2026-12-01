---
category: Changed
changelog: The 4 MiB reattach test in the mux Phase 1 acceptance suite now runs on Windows too.
---
## 2026-11-30 - Mux Phase 1 reattach test runs on Windows

- **Changed:** `reattach_after_more_than_four_mib_of_real_pty_output` is no longer Linux-only; on Windows it prints 2,800 lines of 2 KB through `cmd` on the own console host (the default) and checks that reattaching clients converge.
- **Known limitations:** it has not run on a real Windows host yet; the merge queue's Windows leg is its first run.

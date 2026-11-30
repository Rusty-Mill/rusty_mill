---
category: Added
changelog: "bbp: read-only `profile-set --dir D --task T` prints a task's digest-checked frozen profile set without env values; `path_matches` moves to `rusty_bbp::paths` (#1456 slice 5c)."
---
## 2026-11-30 - bbp profile-set

- **Added:** `bbp profile-set --dir D --task T` (D~lel:1456:profile-set-read, Nano's choice). Loads the task's frozen profile set through `profiles::load`, so the digest is checked, and prints `{"baseline", "protected", "test_paths", "profiles": [{"name", "args"}]}`. Env values, programs, read roots, limits, tree and erosion are never printed. An unknown task, a missing set or a digest mismatch exits non-zero with nothing on stdout.
- **Changed:** the path glob matcher `path_matches` moves unchanged from `rusty_bbp_host::profiles` into a new `rusty_bbp::paths`, so orch can match `protected` with the host's own grammar. The host re-exports it; its call sites are unchanged.

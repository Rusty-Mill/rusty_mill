---
category: Added
changelog: rusty_orch builder run takes --workspace to give a session an alternates clone and a sealed git dir (#1380 S2).
---
## 2026-12-10 - Builder clone from the layered workspace (#1380 S2)

- **Added:** `rusty_orch builder run|rerun --workspace <root>/<project>`: the session is a `git clone --shared` of the workspace base (refreshed from `--repo` under the lock), and its candidate diff is taken through a sealed bare git dir outside the jail, so the agent owns `wt/.git` without affecting the diff. The base objects (and the toolchain, when present) become read roots. Without the flag the worktree path is unchanged.
- **Known limitations:** a test with the real `lel-jail` (agent cannot write `base/` or see another session) is not in this slice; it needs a delegated cgroup and runs with the BaileyAi toy runs. The per-session `run/` dir stays under `--state` for now, and the cargo `CARGO_HOME` read-only question waits for S4.

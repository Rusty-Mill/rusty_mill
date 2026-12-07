---
category: Security
changelog: Bumped cookie 0.18.2 to 0.18.3 in the Ai Env Manager GUI lockfile (GHSA-8wcq-xq25-7fhm).
---
## 2026-12-07 - Ai Env Manager GUI: cookie 0.18.3

- **Security:** `crates/apps/ai_env_manager/gui/Cargo.lock` moves `cookie`
  from 0.18.2 to 0.18.3, which fixes GHSA-8wcq-xq25-7fhm (private cookie
  nonces can repeat in processes that fork). It arrives through
  `tauri-runtime`. The triage in `docs/dependabot-triage.md` found it not
  reachable, and this patch closes the alert anyway. Lockfile only: no
  manifest change.
- **Known limitations:** none.

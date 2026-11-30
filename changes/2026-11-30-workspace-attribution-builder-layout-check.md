---
category: Added
changelog: rusty_mux - workspace-touched-by is checked against the real builder worktree layout (shared clone of a packed repository).
---
## 2026-11-30 - Workspace attribution: builder-layout check

- **Added:** two tests that build a builder worktree with real `git` the way `rusty_bbp_host` does (`clone --shared --no-checkout`, detached `HEAD`, no `origin`) from a fully repacked source, one non-bare and one bare (the LEL 726 layout), and check that `terminal.workspace-touched-by` matches `git status` with the source named by `--git-base`, and is refused without it. This is the positive check Q111 asked for before explorer badges (card #1573).
- **Known limitations:** test-only; no wire, client or behaviour change. Badges stay off until a client slice enables them.

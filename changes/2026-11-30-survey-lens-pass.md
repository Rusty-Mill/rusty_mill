---
category: Added
changelog: "rusty_orch: `lens run` runs the Survey lens's pass first when the config has a `survey` entry (#1456 slice 2)."
---
## 2026-11-30 - Survey pass in lens run

- **Added:** with a `survey` entry, `rusty_orch lens run` runs one Survey pass before the ordinary passes. It asks for the intent lines with no Survey claim yet (any listed provider, no tools), then, with `--baseline <commit>` and no base claim yet, for base-behaviour claims from the listed CLI providers working in a detached worktree of that commit under `--state`. Claims post through the lens's own BBP session and are tainted; a ceiling pauses the task.
- **Known limitations:** `--baseline` is stated by the operator and not checked against BBP until Nano answers Q~lel:1456:baseline-source. No Survey prompt ships yet (slice 4). No paid call runs without Nano's yes (D134). The base-behaviour call is held: a cloud provider reads only a filtered view (D138), which the worktree is not, and every CLI provider is cloud, so it is skipped and logged until a filtered-view slice lands (D~lel:1456:survey-base-call-held, Q~lel:1456:survey-filtered-view).

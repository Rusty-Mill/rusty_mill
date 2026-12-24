---
category: Changed
changelog: replay-analyzer and every consumer decode replays with the first-party rl_replay parser; boxcars is now a test oracle only in replay-analyzer.
---
## 2026-12-24 - replay-analyzer switches to rl_replay (parser slice P3)

- **Changed:** `RlReplayParser` (`replay_analyzer::decode::rl_replay_adapter`) replaces `BoxcarsParser` behind the `ReplayParser` port in every binary, test and example of replay-analyzer, replay-scoring, replay-skills, replay-viewer, replay-pacifist, replay-value, bc-clone, recon-check and rleval-app. `boxcars` is now a dev-dependency of `replay-analyzer` only; its adapter moved to `tests/support/boxcars_adapter.rs` and a differential test requires both adapters to build the same `DecodedReplay` for the three committed samples (a smoke check; it does not qualify the switch).
- **Changed:** `parser_version` reads `rl_replay-1` instead of `boxcars-0.11.5`. It is the only golden difference (`replay-analyzer/tests/golden/42f2.json`); every other digest value is unchanged.
- **Known limitations:** `rl_replay` fails closed on unsupported (pre 868.23.8) or unknown content where `boxcars` was lenient. The explicit `RL_CORPUS_DIR` differential run on the real corpus (owner-gated, not yet done) is what qualifies the switch; it fails closed on an empty or partial inventory, unreadable files, Git LFS placeholders and missing expected ids, and prints exact counts.

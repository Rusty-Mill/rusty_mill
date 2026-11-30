---
category: Added
changelog: orch-lens value score and scheduling policies (event-driven baseline, value-driven) for #596.
---
## 2026-11-30 - orch-lens value score and scheduling policies

- **Added:** `orch_lens::value`, the #596 integer value score (uncertainty × stakes × reversibility × dependents × 100 / cost), and `orch_lens::policy` with the `Policy` trait, `EventDriven` (every job, schedule order) and `ValueDriven` (jobs of the top N claims by value, aged by rounds waited so none starves). `round` takes a run policy and an optional shadow policy whose pick is reported in `Report::shadow`. `rusty_orch lens run` passes `EventDriven`, so its behaviour is unchanged.
- **Added:** the #596 design and Phase B intents, rebuilt into `docs/projects/let-em-loose/`.
- **Known limitations:** pure core only. Nothing persists shadow picks yet and no flag selects a policy; `--policy`/`--shadow`, the orch-store records and `lens shadow` come next, then "the board asks". Fork-and-collapse waits on the #600 builder.

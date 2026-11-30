# #1397 Calibration that acts: design

Status: approved by Nano 2026-11-30 (D~lel:1397:design-approved), with Q80 a and Q81 a. Card #1397
(bbp_factory, M4). Build defaults: D~lel:1397:calibration-build-defaults.

Goal: turn recorded outcomes into one change to the confidence rule that Nano approves, applied
to tasks opened afterwards, while every old log replays to the same outcome (D28, D37).

## What exists on main

- **Thresholds are already per task and in the log.** `ClaimsConfig` (`accept_at` 8,
  `accept_at_strict` 12, `drop_at` −8, `min_authors` 2, settle window, `evidence_base`) is read
  from `bbp open --claims FILE` and recorded in `TaskOpened`. A task replays under the config it
  opened with.
- **Evidence weights are constants.** `rusty_bbp::claims::delta` hard-codes executed +4 / −8,
  cited 2, opinion 1 (D29). They are not in the log.
- **Per-lens track records** exist: `rusty_orch lens record` (D93, D111, D112).
- **Drift.** D37's per-band record ("held, reversed or unknown at a 14-day horizon") is not
  built. Nothing in orch-store records it yet.
- **No real outcomes yet.** Slice 3 waits on #1322 (v0 judged on real runs), which waits on
  #1320 and #1321. Slice 2 doesn't.

## 1. What is measured: `rusty_orch calibrate`

D37 names this command. Its flags and output below are part of this approval.

```
rusty_orch calibrate --bbp <bbp binary> --dir <bbp dir> --state <orch state dir> [--task <task>]... [--propose]
```

**Unit.** One line settlement to `Accepted` (`AcceptLine`) in one epoch of one claim. `Human`
and `Choose` settlements are left out: the score didn't decide them (D92's pivotal scope).

**Clock.** The BBP log has no wall time, so orch-store dates each settlement, as D88 does for
erosion. A new insert-only record, `settlement_seen` (own schema tag, no migration), maps
`(task, claim, epoch)` to `seen_ms` and `seen_rev` when orch first sees the settlement. Both
`lens run` and `calibrate` write it. At the first look past 14 days, `horizon_rev` and
`horizon_ms` are added. If that look comes more than a day after day 14, the horizon was
**missed**: the log can't tell a reversal before day 14 from one after, so the outcome is unknown
(run `calibrate` daily). A settlement first seen late starts its clock late, which only delays
"held". The stamp is stored; the outcome is not. `calibrate` writes these stamps and nothing else.

**Outcome**, folded at read time from `bbp why --claim --at horizon_rev` (D58), so a reversal
after the horizon never changes it and every read gives the same answer:

| Outcome | When, before the horizon |
| --- | --- |
| reversed | the claim leaves `Accepted` through contrary executed evidence (a reopen, even if later re-accepted: under D28 the re-acceptance is a new unit in a new epoch); a contrary executed result on a claim already acted on (D28 escalates it); a later `Human` step out of `Accepted` (D93's "later Nano reversal"); or a failed `golden:` profile in the D112 report named on the settlement |
| held | none of the above, and the horizon has passed. A passed golden report never marks a claim held early |
| unknown | horizon not reached or missed; `Dep` or `Intent` reopen; `intent_changed` escalation; superseded; task abandoned. Counted and shown, never in a rate |

**Bands.** The nominal hold rate of an accept line is the addendum's
`p = 1 / (1 + 3^(−score/4))` at the line's score, not at the score reached: 8 → 90%,
12 → about 96%. A band is one accept line (normal or strict). Each settlement is also tagged
with its **carrying kind**: the evidence kind that gave the most support score at acceptance,
ties going executed, then cited, then opinion. That tag shows when a weight, not a line, is off.

**Output.** One JSON line per band, per band × carrying kind, and per lens (informational, the
lens whose items were on the settlement): n known, held, reversed, unknown, hold rate, 90%
Wilson interval, nominal p, and the claims config the tasks opened with. Rows under different
configs are never pooled. Weighting evidence by lens track record stays out (D37 rejected it).

## 2. Proposal rule

`calibrate --propose` prints at most **one** proposed change, or none:

- Only cells with at least 20 known outcomes (D37). Below that: "not enough data".
- **Too confident** (Wilson upper bound below nominal p): for a band, raise that accept line by 2;
  for a band × kind cell, lower that kind's weight one step.
- **Too cautious** (lower bound above nominal p): the reverse, one step.
- A weight step is 1 for cited and opinion. Executed pass and fail move together and stay 2:1
  (the addendum: "a failing test weighs twice a passing one"), so their step is pass ±1, fail ±2.
- **Floors, never crossed:** opinion can never reach accept on its own (D29); opinion < cited <
  executed pass; `accept_at_strict` ≥ `accept_at` + 2.
- The cell furthest from its nominal p goes first. One change per rule version, so each effect
  is measured on its own.

Comparing many cells will raise some false alarms. One change per version, and Nano approving
each one, keeps that in check. The command only prints; it opens nothing.

## 3. The versioned rule

- **A rule version is a claims config file**, `docs/projects/let-em-loose/rules/confidence-vN.json`,
  passed with `bbp open --claims`. v0 is D29 as it stands. `TaskOpened` records the config, so
  old tasks replay under theirs and only tasks opened afterwards get the new one (D37).
- **Threshold changes need no BBP change.**
- **Weight changes need one additive BBP change**: `ClaimsConfig.weights { executed_pass,
  executed_fail, cited, opinion }`, defaulting to D29 when absent, with `delta` reading it. A log
  without the field replays as before. Open refuses weights that break the floors
  (`bad_claims_config(weights)`). An older bbp must refuse a log that carries `weights` rather
  than ignore the field and replay under D29 weights (`ClaimsConfig` has no
  `deny_unknown_fields` today), so the change bumps the protocol version or uses a field shape
  old binaries reject. Built only when the first approved proposal is a weight change.
- **Tests:** a recorded old log replays to byte-identical outcomes; a config without `weights`
  equals D29; a task under a new rule replays under its own rule; an older-shape reader refuses
  a log with `weights`; open refuses each broken floor.

## 4. Approval path

1. `calibrate --propose` on real data (after #1322).
2. Its table and the one proposed change go to Nano on a decision card and a card comment.
3. Nano's own words decide; recorded as a `[stated]` D-record.
4. One PR adds `confidence-vN.json` (and the weights field, if needed) and makes it the rule
   new opens use. dottiusmaximus reviews and merges.

## What this approval covers

1. `rusty_orch calibrate`: the flags and output in §1.
2. The `settlement_seen` orch-store record.
3. The `ClaimsConfig.weights` BBP change in §3, built only if a weight change is approved.
4. If Nano picks enforcement (Q81): a human-only host record of the current rule version, as D115
   does for erosion limits.

Settled: **Q80 a**, any approved rule change, line or weight, closes the card. **Q81 a**, claims
opens are held to the approved rule through a human-only host record (item 4 is in scope).

## Slices

1. This design (docs only).
2. `rusty_orch calibrate` and `settlement_seen`, tested on synthetic `bbp why` histories. After
   design approval; needs no real data.
3. After #1322 and Nano's approval of one proposal: the rule file, the weights field if needed,
   and the host record (Q81 a).

Done when one approved change is live for new tasks, old logs replay unchanged (tests), and the
change is recorded as a decision.

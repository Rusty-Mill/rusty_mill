# #596 Phase A results

Card #596 · Phase A, shadow ([596-value-scheduling-design.md](596-value-scheduling-design.md) §4) ·
record format: D361

Each run uses the event-driven policy, with the value policy as a report-only shadow. All runs here are
local-only, so they cost $0. Phase A is closed (D~lel:596:phase-a-closed-freeze, 2026-12-07). Runs 1, 2 and
4 are the valid runs; run 3 halted before it measured anything. #708's `min_value` is 800, the p80 of every
valid run. The Phase B value policy is frozen: the D307 weights unchanged, the `value:1` arm, Q82's aging and
Q86's gap order and rotation.

## Run 1: `phase-a-2` (#1166 smoke toy), run 2026-12-04, recorded 2026-12-05

The lens run ran on 2026-12-04 (UTC). The `lens shadow` report was read and this section written on 2026-12-05. An agent reported both from Nano's terminal output on BaileyAi.

| Field | Value |
|---|---|
| Host | BaileyAi, deploy `/opt/lel/current` = main `334290cc3` (1092-deploy.sh) |
| Task | `phase-a-2`, the #1166 smoke toy (`sweep` brief, lens-local.json). `phase-a-1` is an abandoned half-setup with no lens run |
| Flags | `lens run --max-passes 8 --shadow value:3` (policy `event`), inside the 90-minute box |
| Run | `3b646da5605974f1f464d650606ba7de`, 21:02:36Z to about 21:24Z, 7 passes, `ended: Quiet`, exit 0 |
| Calls | 22 attempts, all local: 18 answered and 4 failed. The failures are local-high's HTTP 500 "peg-native format" (transient), local-high's missing `refs`, local-high's empty note, and local's non-JSON reply. 1 job was skipped with no cleared provider |
| Spend | $0 |
| Claims | about 5: seed Q (msg 1), seed A (msg 2), inbox fixture A2 (msg 3, escalated irreversible), and lens claims msg 6 and msg 7 |
| AVC denials | none: `ausearch -m avc -ts 12/04/2026 15:02:00` (local time) printed `<no matches>`, which covers runs 1 to 3 (checked 2026-12-06) |

`rusty_orch lens shadow --task phase-a-2`:

```json
{"task":"phase-a-2","rounds":24,"differ":0,"reordered":2,"only_run":0,"only_shadow":0,"p50":600,"p80":800,"max":1200}
```

**Reading.**
- In no round would `value:3` have picked a different set of jobs. In 2 of 24 rounds it would have run
  the same jobs in another order.
- With about 5 claims and a shadow width of 3, the policy has almost nothing to choose between. This run
  shows that the shadow path works end to end on a live pipeline. It does not measure divergence.
- The p80 of 800 rests on a handful of values, so it is not yet a `min_value` candidate (Q89).

## Run 2: `phase-a-3` (`sweep v1` brief), run and recorded 2026-12-06

The run used `596-phase-a-run2.sh`, the run-2 brief decision. An agent reported it from Nano's terminal output on BaileyAi.

| Field | Value |
|---|---|
| Host | BaileyAi, deploy main `334290cc3` (unchanged since run 1) |
| Task | `phase-a-3`, `sweep v1` brief (11 acceptance lines), tree `/srv/lel/toy-a3` |
| Flags | `lens run --max-passes 12 --shadow value:3` (policy `event`), `task_calls` 150 |
| Run | `8ec19ab056689988ebbf38923ecdb941`, 16:05:09Z to about 16:22Z, 12 passes, `ended: MaxPasses`, exit 0 |
| Calls | 29 attempts, all local: 15 answered and 14 failed, all on local-high: 11 HTTP 500 "peg-native format" (transient) and 3 non-JSON replies. Pass 2's second Propose was skipped with no cleared provider |
| Spend | $0 |
| Claims | 5 in all: seed Q (1), seed A (2, dropped at -8 by the lenses), fixture A2 (3, escalated irreversible), and lens candidates 6 (escalated `Stuck` at -2, budget spent) and 7 |
| Board | `bbp verify` 68 lines, 0 unchained; 0 rejections |
| AVC denials | none: `ausearch -m avc -ts 12/04/2026 15:02:00` (local time) printed `<no matches>`, which covers runs 1 to 3 (checked 2026-12-06) |

`rusty_orch lens shadow --task phase-a-3`:

```json
{"task":"phase-a-3","rounds":36,"differ":0,"reordered":8,"only_run":0,"only_shadow":0,"p50":600,"p80":800,"max":1200}
```

**Reading.**
- Again, `value:3` would never have picked a different set of jobs. It would have reordered them in 8 of 36 rounds.
- The bigger brief did not give the lenses more claims to choose between. Candidates come from the question's
  three proposal slots (Propose(0), Propose(1), Rebel), and local-high's 500s cost one of them. So the open
  claims stayed at about 4, against a shadow width of 3. Brief size is not what limits divergence here: a
  shadow width at or above the open-claim count is.
- The value distribution matches run 1 exactly (p50 600, p80 800, max 1200).
- local-high failed 14 of its 24 calls (58%). Its 500 format error is now the main reliability problem with the
  local providers.

## Run 3: `phase-a-4` (shadow width 1), run and recorded 2026-12-06

Nano chose this run on the Q89 decision card: run 2's script with `SHADOW=value:1`, so that the shadow is narrower
than the open claims and has to choose. An agent reported it from Nano's terminal output on BaileyAi.

| Field | Value |
|---|---|
| Host | BaileyAi, deploy main `334290cc3` (unchanged) |
| Task | `phase-a-4`, `sweep v1` brief, as run 2 |
| Flags | `lens run --max-passes 12 --shadow value:1` (policy `event`), `task_calls` 150 |
| Run | `5240a6f917557d9bdeb05659af9ebf85`, about 3 minutes, `ended: Halted(Board("post: RefUnresolved: msg:0"))`, exit 1 |
| Calls | 2 attempts, both answered. local-high's Propose(1) claim cited `refs: [msg:0]`, which does not exist, and the board refused the post |
| Spend | $0 |
| Board | 1 rejection |
| AVC denials | none (see run 1) |

`rusty_orch lens shadow --task phase-a-4`:

```json
{"task":"phase-a-4","rounds":1,"differ":1,"reordered":0,"only_run":0,"only_shadow":1,"p50":800,"p80":1200,"max":1200}
```

**Reading.**
- Not usable. `differ: 1` is not divergence: the run halted before the architect's third job (Rebel) ran, so that
  job shows only on the shadow side. All three architect jobs were on one claim (msg 1), so `value:1` had nothing
  to cut. The p80 of 1200 rests on one round.
- The halt is a bug in orch-lens, not in the run. `partial()` in `orch-lens/src/round.rs` turns every refused post
  into `Halt::Board`, even when nothing landed, so one bad reference from a model ends the whole run (Q51). In
  Phase B that would end a paid paired run. It should be fixed before Phase B.
- Next: rerun as `phase-a-5` with the same flags.


## Run 4: `phase-a-5` (shadow width 1, rerun), run 2026-12-06, recorded 2026-12-07

This is the rerun of run 3 (D376), with the same flags, after run 3 halted. It ran before #2149 (the refused-post fix, D377/D378) merged. An agent reported it from Nano's terminal output and the run's files on BaileyAi.

| Field | Value |
|---|---|
| Host | BaileyAi, deploy main `334290cc3` (unchanged; it does not include #2149's refusal handling) |
| Task | `phase-a-5`, `sweep v1` brief, as runs 2 and 3 |
| Flags | `lens run --max-passes 12 --shadow value:1` (policy `event`), `task_calls` 150 |
| Run | `2b2a27939ff510bb82feab01eb619b5f`, 21:18:33Z to 21:35:15Z, 9 passes, `ended: Quiet`, exit 0 |
| Calls | 22 attempts, all local: 10 answered and 12 failed. local-high failed 11 of its 18 (61%): 7 HTTP 500 "peg-native format" (transient) and 4 notes outside 1 to 500 characters. local failed 1 (no `refs`). 1 job was skipped with no cleared provider |
| Spend | $0 |
| Claims | seed Q (1), seed A (2, dropped at -8), fixture A2 (3, escalated irreversible), lens candidates 6 and 7 (7 dropped at -10) |
| AVC denials | none: `ausearch -m AVC -ts 12/06/2026 15:18:00` printed `<no matches>` |

`rusty_orch lens shadow --task phase-a-5`:

```json
{"task":"phase-a-5","rounds":30,"differ":3,"reordered":0,"only_run":3,"only_shadow":0,"p50":200,"p80":800,"max":1200}
```

**Reading.**
- This is the first divergence in Phase A. Three rounds had jobs on two claims. In each of them, `value:1` would have held back one job that the run ran. That is what a shadow width of 1 must do, so the result confirms the mechanism, not the quality of the choice. Whether value scheduling picks better is Phase B's question.
- The 3 held-back jobs are about 14% of the run's 22 attempts, and some would only have been delayed, not saved. Phase B's bar is at least 20% fewer tokens on 4 of 5 intents, so boards this small may not reach it.
- p80 is 800 in all three valid runs (runs 1, 2 and 4; run 3 halted after 1 round and measured nothing). p50 fell to 200, from 600 in runs 1 and 2.
- local-high failed 58% of calls in run 2 and 61% here. It is not reliable enough for a paid Phase B arm as it stands.

**Grounding audit.**
- Claim 3 (fixture A2), escalated at +12: its two votes (msg 4, 5) are fixtures and ungrounded, so its grounded score is 0. It is safe to drop.
- Claim 2, dropped at -8: msg 8 cites brief line 11 (symlinks are never followed or deleted) and msg 9 cites line 15 (a file that cannot be deleted is reported on stderr). Both are grounded, so the drop stands, although the arguments are speculative.
- Claim 7, dropped at -10: the drop does not hold up on grounded evidence.
  - msg 12 and msg 15 say `walkdir` follows symlinks by default. Its `follow_links` setting is off by default.
  - msg 15 rests only on that, so it is ungrounded. msg 12 keeps its other point, line 12's "sorted by path".
  - msg 10 is grounded in lines 10 and 11.
  - That leaves a grounded score of -6 at most, short of the -8 drop line. No action is needed, since this task is never built. Record it as a grounding miss by the lenses.

Nano closed Phase A after this run (2026-12-07, D~lel:596:phase-a-closed-freeze). `min_value` is 800 for #708, and the Phase B value policy is frozen with the `value:1` arm.

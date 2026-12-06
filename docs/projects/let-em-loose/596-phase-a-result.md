# #596 Phase A results

Card #596 · Phase A, shadow ([596-value-scheduling-design.md](596-value-scheduling-design.md) §4) ·
record format: D~lel:596:phase-a-record

Each run uses the event-driven policy, with the value policy as a report-only shadow. All runs here are
local-only, so they cost $0. Phase A stays open until Q89 is settled. `min_value` for #708 stays unset,
and the D307 weights stay unchanged and unfrozen.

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
| AVC denials | not yet checked (open): the read-back step's sudo prompt timed out |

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

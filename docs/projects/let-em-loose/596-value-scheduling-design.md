# #596 Value-driven scheduling: design

Card #596 · design v0 of 2026-11-02, approved by Nano (D36, D~lel:596:schema-api-approved) · rebuilt 2026-11-30

> **Provenance.** The original file lived only in project files and was lost (see D94 for the rule
> this breaks). This copy is rebuilt from card #596's design comment of 2026-11-02, the status
> comment of 2026-11-02 20:40Z, and D36, D57, D~lel:596:value-weights, D~lel:596:pending-runs-cost and D~lel:596:schema-api-approved. Where those sources disagree, the
> DECISIONS.md row wins. Nothing here is new design.

## Why

Loop-driven and event-driven scheduling both answer only "when does an agent get to act?". This
experiment asks "what is worth doing next?" and tries three mechanisms as one system: value
scoring, the board asking targeted questions, and fork-and-collapse. Events stay the plumbing.

## Where it lives (D36)

Everything is in orch, behind a `Policy` trait in orch-lens, with **no BBP change**. The score is a
scheduling policy, not a board rule. It reads only what `claim_card` and `claims_delta` already
expose, so the formula can change without touching replayed logs. Roles stay out of BBP.

## 1. Value score

A pure integer function in `orch_lens::value`:

```
value = uncertainty × stakes × reversibility × dependents × 100 / cost
```

| Term | Definition |
| --- | --- |
| uncertainty | the claim's frozen accept line − \|score\|; floor 1 while the claim is open |
| stakes | Low 1, Medium 2, High 4 (D~lel:596:value-weights, same ratio as D29's budgets) |
| reversibility | reversible 1, irreversible 2 (D~lel:596:value-weights) |
| dependents | 1 + open transitive dependents, capped at 8, cycle-safe |
| cost | 1 + the claim's in-flight jobs in orch's scheduler state + 3 while nothing is built; a question never pays the +3 (D~lel:596:pending-runs-cost) |

- A settled or over-budget claim scores 0.
- Ties go to the older claim.
- Weights may move during Phase A and are frozen before Phase B (D~lel:596:value-weights).
- `ValueDriven` ranks by value × (1 + rounds waited), so no claim starves. Whether to keep this
  aging is open as Q77.

## 2. The board asks

Each admission slot takes the top-value claim and names the gap that stops it settling:

1. no execution;
2. a single author;
3. contested;
4. no source;
5. untested risk.

The gap becomes one templated question. Nano approved the design with lens rotation
(remind-me mem_f4df31cb57b840bc8f88e140b13ba3cc): the lens asked rotates across the lenses
and models eligible for that gap kind, and never the claim's author. This replaces the v0
card wording, "the first lens whose config answers that gap kind". The #594 independence rules
still apply: blind first, and no lens answers its own claim. The answer is an ordinary BBP
post. The question record lives in orch-store, not in BBP.

#708's alien review lens is one more answering lens this routing can pick; its trigger is this
score (D75 Q1).

## 3. Fork and collapse

A claim forks only when all of these hold:

- it was contested on two consecutive asks;
- it is reversible;
- it has at least 4 budget units left;
- forking is cheaper than arguing;
- no other fork is open on the task.

The fork adds two candidate claims: the current approach and the top counter's alternative. Each is
built in its own sandboxed worktree, capped at 2 units and 30 minutes. Evidence decides. On a tie,
the simpler or cheaper branch wins and the reason is recorded; it goes to Nano as `choose` only if
the intent marks the domain as taste (D36). The loser's worktree is discarded and its artifacts stay
in the log. This waits on the #600 builder.

## 4. Evaluation

**Phase A, shadow.** Event-driven scheduling runs; the value policy logs what it would have picked
(`Report::shadow`, then the orch-store shadow records). This measures divergence only, and gives
#708 its `min_value` (the 80th percentile of Phase A values).

**Phase B, paired runs.** Five intents ([596-phase-b-intents.md](596-phase-b-intents.md)), each run
once per arm in a fresh repo, fork off.

- Primary metric: the pass rate on a holdout suite frozen before any run (D37,
  [1236-holdout-suite-design.md](1236-holdout-suite-design.md)).
- Also measured: tokens, time to settle, units, reversals, escalations, and Nano's blind 1-5 rating.

**Pre-registered rule (D36, D57).** Value scheduling becomes the default only if all hold:

1. holdout result no worse on 5 of 5 (at most one more failing holdout test than the baseline);
2. at most 80% of the baseline's tokens on at least 4 of 5;
3. total escalations no higher than the baseline;
4. erosion delta no worse than the baseline's on at least 4 of 5.

## 5. Approved schema and API items (D~lel:596:schema-api-approved)

- the orch-lens `Policy` trait and its config;
- orch-store question and shadow records;
- the `--policy` and `--shadow` flags and `rusty_orch lens shadow`;
- the experiment intents and holdouts in Factory.

## Build order

| Slice | Content | Waits on |
| --- | --- | --- |
| 1 | value score, `Policy`, `EventDriven`, `ValueDriven`, shadow pick in `round` | nothing |
| 1b | `--policy`/`--shadow`, orch-store shadow and question records, `lens shadow` | slice 1 |
| 2 | the board asks | slice 1b |
| A | Phase A shadow run on BaileyAi | slice 1b, a live pipeline |
| B | Phase B paired runs | holdouts frozen; spend authorization (D38) |
| 3 | fork and collapse | #600 builder (#1318) |

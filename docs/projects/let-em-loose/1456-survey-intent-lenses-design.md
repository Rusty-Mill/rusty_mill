# #1456 Survey and Intent lenses

Status: design, awaiting Nano's approval. No code before it (D25).
Card: Mill Board #1456 (`bbp_factory`), split from #758 item 4 (D128). D62 approved the two
lens kinds only; this document is their behaviour. Released by D164 (freeze lifted).
Defaults recorded as D275-D277, Q71 and Q72. Nano chose Survey for greenfield seeding too (D281).

## Gap

- **Seeding.** The approved #600 design (D66, `600-builder-session-design.md` §3) seeds one claim
  per intent line before design starts, but no lens does it yet. Survey does, on every task (D281).
- **Brownfield.** `bbp open --base` pins a green baseline (D62, D86), but nothing writes down
  what the existing code already does. Builders can break unstated behaviour that no frozen test
  covers. Survey also states that behaviour as claims, so it gets scored, tested and held.
- **Intent revisions.** `bbp human intent --brief F --claims … --domains …` reopens the claims an
  intent change affects (D59). Nano picks `affects` by hand from the claim list. The Intent lens
  suggests it; Nano still states it (Q3).

## Survey lens (D275, D276, D281)

**Config.** One optional top-level entry in the lens config, like `alien` (D78, D99):

```json
"survey": { "id": "survey", "prompt": "lenses/survey.md", "providers": ["…"], "max_claims": 10 }
```

No lens `kind` key (GOLDFISH-REVIEW M6): Survey is a pass outside the scheduler, so it never
enters `lens_states`. Its `id` is its own BBP role, distinct from every ordinary lens id.

**Trigger.** When the `survey` entry is configured, `rusty_orch lens run` runs one Survey pass on
every task, before the ordinary passes. There is no flag. Once per task, judged from BBP with no
orch-store record: a rerun posts only for intent lines that have no survey claim yet, and
base-behaviour claims only when the task has none.

**Input.** The frozen brief, always. With a `baseline`, also the base tree at that commit, read
with read-only tools. A cloud provider reads
only the filtered view (D138); `sensitive` stays local (D59). Taint applies as for any lens: each
post's class is the maximum of its domain's class and the highest class in its context.

**Output.** Ordinary claims with no `answers` (optional in BBP), in two sorts:

| | Intent-line claims | Base-behaviour claims |
|---|---|---|
| When | every task | only with a `baseline` |
| How many | exactly one per `always`/`never`/`example`/target line (D178's line identity) | up to `max_claims`, default 10; extras dropped and logged |
| `domains` | `tests` plus the line's domain | `tests` plus the code-area domain |
| text | the line, stated as testable behaviour; `reversible` set per line | one observable behaviour of the base at `baseline` |
| `refs` | the brief and the line | the files it was read from (D149) |

Intent-line claims are not capped: the frozen intent already bounds them, and a cap would drop
lines silently. A line the reply misses or doubles is logged, and the next run fills it. A task's
Survey total is at most its intent lines plus `max_claims`.

Survey posts no evidence and no tests. Review lenses score its claims like any other, and it never
reviews its own (D34). Tests arrive as builder candidates on those `tests` claims, through the
protected-path exemption and the non-author support rule (D37). For the intent-line claims these
are #600's visible `suite:*` tests. #600 §2 freezes `suite:*` at open, so the interim is that the
`suite:*` profiles freeze a command over `tests/frozen/**` and the files arrive on accepted
`tests` claims before design candidates (Q72). The holdout suite is not touched (D261, D264).

**Cost.** Every call goes through the meter, the task ceilings and the breaker (observe, D86).
Default providers are local; a paid provider needs Nano's yes (D134).

## Intent lens (D277)

`rusty_orch lens intent --dir D --task T --draft FILE`:

1. reads the current brief, the draft brief at FILE and the task's claim lines;
2. asks the configured Intent lens once (raw prefix, like D99; providers must clear the highest
   class among the claims shown; metered against the task);
3. prints one line and posts nothing:

```
bbp human intent --brief FILE --claims msg:4,msg:9 --domains storage
```

Nano runs or edits that line, so `intent_revised` stays a human operation (D59). Showing the
suggestion in the inbox needs a new board API, so it waits (Q71).

## What does not change

No BBP or orch-store schema. Lenses still post only claims and evidence. Nano states `affects`. No
merge authority, no erosion override, holdouts untouched, breaker stays in observe, no paid calls
without Nano.

## Needs Nano's approval

1. **This design**, including the new `lens intent` CLI surface and the `survey` config entry
   that turns the pass on inside `lens run`.
2. ~~Greenfield seeding.~~ **Answered (D281):** Survey seeds both, one claim per intent line on
   every task plus base-behaviour claims when a `baseline` exists (Nano, decision card,
   2026-11-30). The trigger and cap above follow it (D275, D276). How the seeded tests become the
   frozen `suite:*` set stays open as Q72, with interim a) above.

## Build slices (after approval)

1. `orch-lens`: `survey` config parse + validation, claim-shape check, cap. Pure, unit tested.
2. `rusty_orch lens run` Survey pass: intent-line enumeration, the per-line once-per-task check
   against BBP, meter wiring.
   Test against a scripted provider (no paid API).
3. `rusty_orch lens intent`: context assembly, suggestion parse, printed line. Scripted-provider
   test; golden for the printed command.
4. `lenses/survey.md` and `lenses/intent.md` prompts (#1123 style).

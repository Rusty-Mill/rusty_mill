# #1456 Survey and Intent lenses

Status: design, awaiting Nano's approval. No code before it (D25).
Card: Mill Board #1456 (`bbp_factory`), split from #758 item 4 (D128). D62 approved the two
lens kinds only; this document is their behaviour. Released by D164 (freeze lifted).
Defaults recorded as D275-D277 and Q71; one question for Nano below.

## Gap

- **Brownfield.** `bbp open --base` pins a green baseline (D62, D86), but nothing writes down
  what the existing code already does. Builders can break unstated behaviour that no frozen test
  covers. The Survey lens states that behaviour as claims, so it gets scored, tested and held.
- **Intent revisions.** `bbp human intent --brief F --claims … --domains …` reopens the claims an
  intent change affects (D59). Nano picks `affects` by hand from the claim list. The Intent lens
  suggests it; Nano still states it (Q3).

## Survey lens (D275, D276)

**Config.** One optional top-level entry in the lens config, like `alien` (D78, D99):

```json
"survey": { "id": "survey", "prompt": "lenses/survey.md", "providers": ["…"], "max_claims": 10 }
```

No lens `kind` key (GOLDFISH-REVIEW M6): Survey is a pass outside the scheduler, so it never
enters `lens_states`. Its `id` is its own BBP role, distinct from every ordinary lens id.

**Trigger.** `rusty_orch lens run --survey` (off by default) runs one Survey pass before the
ordinary passes, and only when the task's frozen profile set names a `baseline`. It is skipped
when the task already holds a claim authored by the survey role, so it runs once per task with
no orch-store record.

**Input.** The base tree at `baseline`, read-only tools, plus the brief. A cloud provider reads
only the filtered view (D138); `sensitive` stays local (D59). Taint applies as for any lens: each
post's class is the maximum of its domain's class and the highest class in its context.

**Output.** Up to `max_claims` ordinary claims (extra replies are dropped and logged):

| Field | Value |
|---|---|
| `answers` | none (optional in BBP) |
| `domains` | `tests` plus the code-area domain |
| text | one observable behaviour of the base at `baseline` |
| `refs` | the files it was read from (D149) |

Survey posts no evidence and no tests. Review lenses score its claims like any other, and it never
reviews its own (D34). Characterisation tests arrive as builder candidates on those `tests` claims,
through the protected-path exemption and the non-author support rule (D37). The holdout suite is
not touched (D261, D264).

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

1. **This design**, including the two new CLI surfaces: `lens run --survey` and `lens intent`.
2. **Greenfield seeding (conflict with #600).** The approved #600 design (D66,
   `600-builder-session-design.md` §2-§3) says a "Survey/Intent lens" seeds one claim per intent
   `always`/`never`/`example`/target line and writes the `suite:*` tests, on every task. The card
   gives Survey brownfield only. Which lens seeds greenfield?
   - **a) (recommended)** Survey seeds both: one claim per intent line on every task, plus
     base-behaviour claims when a `baseline` exists. `suite:*` files come from builders on those
     `tests` claims, before design candidates. Keeps D66's seed step without a third lens; a lens
     cannot write files, so this is the existing path.
   - b) Survey is brownfield-only, as the card says; #600's intent-line seed and `suite:*` move to
     a new card.
   - c) The Intent lens also seeds greenfield; Survey stays brownfield.

   With a), the trigger becomes "once per task" instead of "once per brownfield task", and the
   default cap rises to cover the intent lines (proposed: intent lines + 10).

## Build slices (after approval)

1. `orch-lens`: `survey` config parse + validation, claim-shape check, cap. Pure, unit tested.
2. `rusty_orch lens run --survey`: the pass, the once-per-task check against BBP, meter wiring.
   Test against a scripted provider (no paid API).
3. `rusty_orch lens intent`: context assembly, suggestion parse, printed line. Scripted-provider
   test; golden for the printed command.
4. `lenses/survey.md` and `lenses/intent.md` prompts (#1123 style).

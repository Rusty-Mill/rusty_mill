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
"survey": { "id": "survey", "prompt": "lenses/survey.md", "providers": ["…"], "max_claims": 10,
            "collect": ["cargo", "test", "--", "--list"] }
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
are #600's visible `suite:*` tests, sealed before the first design candidate by the check below
(Q72). The holdout suite is not touched (D261, D264).

**Cost.** Every call goes through the meter, the task ceilings and the breaker (observe, D86).
Default providers are local; a paid provider needs Nano's yes (D134).

## Suite admission check (Q72 interim)

A frozen command alone proves nothing about which tests exist. So orch's builder admission (#600
§4.1, D66, D177) refuses every **design** builder until the task's suite is sealed. Builders on
Survey's own `tests` claims are not gated. No BBP schema, no orch-store record: everything is
derived from the claim log and the repo, which replay deterministically (D28).

**Seal point.** The first BBP revision at which all of these hold. Until then, design builders
wait; waiting is not a failure.
1. **Every intent line is covered.** Each frozen `always`/`never`/`example`/target line (D178's
   line identity) has a Survey claim. A line with none blocks the seal, and the next run posts
   one (D275).
2. **Every intent-line claim is accepted, or dropped by Nano.** A lens or engine drop leaves the
   line untested, so it blocks the seal. Nano clears it in one of two ways. He can override with
   a human `accept`, or reopen the claim until it is accepted (C-R8). Or he can drop it himself,
   which the log shows as his human principal: the line is then listed as uncovered in the
   admission report, and does not block.
3. **Base-behaviour claims (with a `baseline`) are settled**, as `accepted` or `dropped` by
   anyone. They are optional, so a drop does not block.
4. **The manifest below is non-empty**, and every accepted Survey claim has at least one
   collected test.

**Seal manifest**, computed at the seal revision:
1. Each accepted Survey claim has a current candidate whose diffs touch only `protected` paths
   (the protected-path exemption for `tests` claims, addendum § Protected test paths; non-author
   support, D37).
2. orch applies those diffs to `baseline`, in ascending claim id order. Diffs that do not apply
   together fail closed.
3. The manifest is the list of accepted claim ids with their current candidate ids, plus
   `(path, sha256)` for **every** file matching `protected` in the resulting tree. This covers
   files those diffs modify or delete, not just files they add. The seal revision binds it to
   the task, so it needs no stored field.
4. **Collected tests.** A runner report can't show this: `ProfileResult` holds only `name`,
   `exit_code` and `failed` (`rusty_bbp/src/record.rs`). A zero-test run gives exit 0 and failed 0,
   the same as a passing one. The `log` artifact is runner-written, but test code can print into
   it, so a line in it proves nothing. So orch runs the collection itself, read-only and
   sandboxed on the manifest tree, as it runs alien probes (D96). The collection command comes
   from the `survey` config, for example `cargo test -- --list` (Rust, D263). It must print at
   least one test from each accepted claim's files. orch makes the check, and orch is the one
   doing the gating, so no BBP evidence is needed.

**Each design-builder admission** recomputes the manifest and the collection from the current log
and compares them with the seal.

| Fails closed (no design builder admitted) | Caught by |
|---|---|
| Fewer Survey claims than intent lines, or an intent-line claim dropped by anyone but Nano | seal point 1, 2 |
| Every Survey claim dropped, or no accepted claim has a candidate: an empty manifest | seal point 4 |
| A Survey candidate's diffs touch a non-protected path, or don't apply together | manifest 1, 2 |
| A protected file missing, added, changed or deleted compared with the seal | manifest 3, recompute ≠ seal |
| Zero tests collected for an accepted claim, or the collection command fails | manifest 4 |
| A sealed claim reopened, superseded or given a new candidate | recompute ≠ seal (candidate ids) |
| A builder diff adds, changes or deletes a protected file | host `protected_path` (CL-79); `base_test_changed` for files at base (D86) |

A refusal is a line in the runner log and in the admission report. Raising it in the inbox would
need a new `task_paused` reason, which is a BBP schema change and is not proposed here.

**Every design candidate** starts from `baseline` plus the manifest's diffs, and lists those diffs
as the addendum allows for an accepted `tests` claim's current candidate. So its `suite:*` run
executes exactly the sealed files.

**Reconciling #600 §2 ("frozen at open").** What is frozen at open stays frozen: the `suite:*`
profile commands, `protected` and `baseline` (all in `profile_digest`). The file set is frozen
later, at the seal, before any design candidate exists. That keeps §2's purpose (no candidate
ever sees a suite it could have shaped) but changes its wording. Amending an approved design
(D66) needs Nano: see below.

**Open conflict: greenfield red tests.** An intent-line test is red until the feature exists. A
red run puts its profile in `failing(c)`, and a failing profile blocks acceptance (addendum §
Failing runs block, D30). So as written, a greenfield seed `tests` claim can never be accepted,
and the seal never happens. Base-behaviour claims are green at `baseline` and are not affected.
This needs Nano (below).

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
2. **Q72: how seeded tests become the frozen `suite:*` set.** Interim: the suite admission
   check above. To adopt it, Nano must:
   - amend #600 §2 (D66) from "frozen at open" to "commands frozen at open, files sealed before
     the first design candidate";
   - settle the greenfield red-test conflict with D30 ([agreed]). Options:
     a) a separate seed task writes and accepts the intent-line tests before the real task
     opens, so they sit in `baseline`, are frozen at open as §2 says, and need no D30 change.
     But `bbp open --base` refuses a red baseline unless those profiles are outside the
     baseline's build suite (D86);
     b) an addendum change, so a `tests`-only candidate is not blocked by failures in files it
     adds itself. This reverses part of D30 and is a BBP rule change.
   - say whether the orch-run collection is enough. The alternative is a `collected` count in
     the runner's `ProfileResult`, which is a BBP schema change and is not proposed here.

## Build slices (after approval)

1. `orch-lens`: `survey` config parse + validation, claim-shape check, cap. Pure, unit tested.
2. `rusty_orch lens run` Survey pass: intent-line enumeration, the per-line once-per-task check
   against BBP, meter wiring.
   Test against a scripted provider (no paid API).
3. `rusty_orch lens intent`: context assembly, suggestion parse, printed line. Scripted-provider
   test; golden for the printed command.
4. `lenses/survey.md` and `lenses/intent.md` prompts (#1123 style).

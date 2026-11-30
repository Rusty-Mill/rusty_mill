# #1456 Survey and Intent lenses

Status: approved by Nano as written, 2026-11-30 (D~lel:1456:design-approved; satisfies D25). Q72 answered (D~lel:1456:q72-orch-run-collection).
Card: Mill Board #1456 (`bbp_factory`), split from #758 item 4 (D128). D62 approved the two
lens kinds only; this document is their behaviour. Released by D164 (freeze lifted).
Defaults recorded as D~lel:1456:survey-runner-pass, D~lel:1456:survey-claim-shape, D~lel:1456:intent-cli-suggestion, Q71 and Q72. Nano chose Survey for greenfield seeding too (D~lel:1456:survey-seeds-both),
with red seed tests written in a separate seed task (D~lel:1456:seed-task-for-red-tests).

## Gap

- **Seeding.** The approved #600 design (D66, `600-builder-session-design.md` §3) seeds one claim
  per intent line before design starts, but no lens does it yet. Survey does, on every task (D~lel:1456:survey-seeds-both).
- **Brownfield.** `bbp open --base` pins a green baseline (D62, D86), but nothing writes down
  what the existing code already does. Builders can break unstated behaviour that no frozen test
  covers. Survey also states that behaviour as claims, so it gets scored, tested and held.
- **Intent revisions.** `bbp human intent --brief F --claims … --domains …` reopens the claims an
  intent change affects (D59). Nano picks `affects` by hand from the claim list. The Intent lens
  suggests it; Nano still states it (Q3).

## Survey lens (D~lel:1456:survey-runner-pass, D~lel:1456:survey-claim-shape, D~lel:1456:survey-seeds-both)

**Config.** One optional top-level entry in the lens config, like `alien` (D78, D99):

```json
"survey": { "id": "survey", "prompt": "lenses/survey.md", "providers": ["…"], "max_claims": 10,
            "collect": ["…", "{path}"] }
```

`collect` is the **listing** argv that orch runs itself at the seal (D~lel:1456:q72-orch-run-collection). `{path}` is replaced
by one test file, or by `tests/frozen` for the whole set. The command must exit 0 and print one
test id per line: non-empty, no duplicates, nothing else on stdout. For Rust it is a wrapper that
maps the file to its test target and runs `cargo test --test <target> -- --list`; for the dedup
seam tests it is the seam test runner's list mode. It is not the seed
task's compile-only `build-tests` profile (below), which runs no listing and proves nothing about
collection.

No lens `kind` key (GOLDFISH-REVIEW M6): Survey is a pass outside the scheduler, so it never
enters `lens_states`. Its `id` is its own BBP role, distinct from every ordinary lens id.

**Trigger.** When the `survey` entry is configured, `rusty_orch lens run` runs one Survey pass on
every task, before the ordinary passes. There is no flag. Once per task, judged from BBP with no
orch-store record: a rerun posts only for intent lines that have no survey claim yet, and
base-behaviour claims only when the task has none. Under D~lel:1456:seed-task-for-red-tests this pass runs in the seed task, and the real task
runs none (see Seed task).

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
are #600's visible `suite:*` tests. They are written in a seed task and land in the real task's
`baseline` (D~lel:1456:seed-task-for-red-tests; see below). The holdout suite is not touched (D261, D264).

**Cost.** Every call goes through the meter, the task ceilings and the breaker (observe, D86).
Default providers are local; a paid provider needs Nano's yes (D134).

## Seed task and suite seal (D~lel:1456:seed-task-for-red-tests, D~lel:1456:q72-orch-run-collection)

Intent-line tests are red until the feature exists, and a red run blocks acceptance (D30). So
they are written and accepted in a **seed task** before the real task, and they reach the real
task as part of its `baseline`, frozen at open as #600 §2 says (D66, D~lel:1456:seed-task-for-red-tests). Survey's claims
(D~lel:1456:survey-claim-shape, D~lel:1456:survey-seeds-both) live in the seed task. "Survey runs on every task" (D~lel:1456:survey-seeds-both) reads as "every real task
gets a seed task". This is the design's reading, not Nano's words.

**1. Open the seed task.** A claims-mode task `<task>-seed` on the same repo, opened with
`--base` at the real task's intended base: the intent commit for greenfield (D266), the existing
base for brownfield. Its frozen profile set:
- `protected` = `tests/frozen/**`;
- `build-tests`: **compile only**, no listing and no run (Rust: `cargo test --no-run`). It is
  green at base. A tests claim's candidate fails it only if its tests don't build, so D30 holds
  without blocking red-by-design tests. It is a runner profile; collection is `survey.collect`,
  which orch runs (step 3.4);
- `suite:base` (brownfield only): the base-behaviour tests. They must pass at base, since they
  characterise it.

**2. Survey posts there.** The Survey pass runs in the seed task (D~lel:1456:survey-runner-pass): one claim per intent line,
plus base-behaviour claims with a `baseline` (D~lel:1456:survey-claim-shape). Builders write each claim's tests as a
`tests`-only candidate (protected-path exemption; non-author support, D37).

**3. Seal the seed task.** orch checks, at one BBP revision:
1. **Full coverage.** Every frozen intent line (D178's line identity) has a Survey claim, or on a
   re-seed inherited evidence (below). Each claim is `accepted`, or `dropped` by Nano's own human principal. A drop by the lens or engine blocks
   until Nano accepts, reopens or drops the claim himself (C-R8). A line he drops is listed as
   uncovered in the seal report.
2. **Settled base claims.** Base-behaviour claims are settled, `accepted` or `dropped`. They are
   optional.
3. **Manifest.** The diffs of each accepted claim's current candidate touch only protected paths.
   Applied to `baseline` in ascending claim id order, they give the seal tree. Diffs that don't
   apply together fail closed. The manifest holds the accepted claim and candidate ids, plus
   `(path, sha256)` of **every** file matching `protected` in the seal tree, so modifications
   and deletions count, not only additions.
4. **Collected, per claim (D~lel:1456:q72-orch-run-collection).** A runner report can't show collection: `ProfileResult` holds
   only `name`, `exit_code` and `failed` (`rusty_bbp/src/record.rs`). So orch runs `survey.collect`
   itself, read-only and sandboxed on the seal tree, as it does alien probes (D96). Binding is by
   file, through BBP data alone:
   - **File map.** Each file under `tests/frozen/**` that differs from `baseline` maps to the one
     accepted claim whose current candidate's **own** diffs add or change it. Own diffs are the
     ones first stored with that candidate, not diffs it lists from another accepted claim.
   - **Per-file listing, every file.** orch runs `collect` once for **every** file under
     `tests/frozen/**` in the seal tree, mapped or not, and once for every such file at
     `baseline`. This gives the **full listing**: `(file, test id)` pairs, with every id bound to
     its file. A mapped file's **new ids** are its seal-tree ids minus its own baseline ids; they
     belong to its claim. Ids a file keeps from `baseline`, and ids in unmapped files, are bound
     to a file but are evidence for no claim (except by inheritance on a re-seed, below).
   - **Whole listing, cross-check only.** orch runs `collect` once on `tests/frozen` in the seal
     tree. Its ids must equal the ids of the full listing, as sets. An id in the whole listing
     that no per-file run printed has no file binding, and the seal fails closed.
   - The seal records two sets in the seal report and the manifest digest: the **evidence**
     triples `(claim, file, test id)` and the full listing. Evidence proves each claim; the
     full listing is what admission re-checks.

   Why by file: listing each candidate alone, against `baseline`, double-counts any candidate
   that lists another claim's diffs. Ids that carry no path can't be traced by name. The file
   map comes straight from stored diffs, which no lens or builder can rewrite.

Every failure fails closed: no seal, and the real task can't be opened from it. That includes,
for collection:
- an accepted claim whose mapped files have zero new ids (ids kept from `baseline` don't count);
- a changed file touched by the own diffs of two candidates, or of none;
- an id in the whole listing that is missing from every per-file listing (no file binding);
- an id listed under two files or two claims;
- a listing that exits non-zero, times out, or prints empty or duplicate lines;
- an **orphan**: a full-listing id that some seal in the chain added (fresh evidence in this seal
  or an earlier one) and that is now evidence for no current intent line or accepted or
  inherited base-behaviour claim. The seal report lists each orphan by file and id.

  **Pre-existing tests are not orphans.** Ids already under `tests/frozen/**` at a *first* seed
  task's `baseline` are the project's own frozen tests, green at base (`suite:base`). The seal
  records them as the `pre_existing` set of `(file, id)` pairs; a re-seed inherits its parent's
  set unchanged. They are evidence for no claim and need none. They must stay in the full
  listing: one that disappears fails closed, and changing their files is already
  `base_test_changed` (D86), so it reaches Nano through C-R6.

**Re-seed after an intent revision (D~lel:1456:reseed-inheritance).** The new seed task opens on the old seed commit (step 5).
Its parent seal is authenticated without stored state:
- `lens seal` writes the parent seed task id as a trailer in the seed commit.
- orch recomputes that task's seal from its BBP log, and requires the manifest to equal the new
  `baseline`'s protected tree. Any mismatch means no parent: every line needs fresh evidence.

Lines are compared by their canonical record (section, D178 id, text; see Intent identity) between
the parent's sealed intent and the current brief:
- **Unchanged line:** its parent evidence triples are inherited if every `(file, id)` is still in
  the new full listing. Survey posts no claim for it, refining D~lel:1456:survey-claim-shape's "one per line" for a re-seed.
  If any inherited id is gone, the line needs a fresh claim.
- **Added line:** a fresh Survey claim, which needs at least one new id.
- **Changed line:** same D178 id, but a different section or text. Moving a bullet between
  `always` and `never` is a changed line even when its words are identical, and it inherits
  nothing. It gets a fresh Survey claim, which needs at least one new id. Its candidate must also
  delete or rewrite the parent tests of the old line; any that remain are orphans.
- **Removed line:** Survey posts one retirement claim ("line X removed; its tests are retired"),
  whose candidate deletes those tests. It needs no new ids.

**Base-behaviour evidence.** The parent's accepted base-behaviour claims describe the base tree,
not intent lines, so an intent revision does not touch them. Each one's evidence triples are
inherited, under the parent's claim id and text, if every `(file, id)` is still in the new full
listing. Inherited triples count as current evidence, so their tests are not orphans. A re-seed
with any inherited base-behaviour evidence counts as having base-behaviour claims, so Survey posts
no new ones (D~lel:1456:survey-claim-shape's "only when the task has none"). To drop one, Survey or a lens posts a
retirement claim for it, `reversible: false` like the line retirements below, whose candidate
deletes its tests. If an inherited id is gone without one, the behaviour is listed as lost in the
seal report and the seal fails closed.

Changing or deleting a test file already at the seed task's `baseline` is refused
`base_test_changed` unless the claim is `reversible: false` (D86). So Survey posts changed-line
and retirement claims as `reversible: false`, and C-R6 sends them to Nano. No test that a sealed
line depends on goes away without his decision.

**Intent identity.** The seal also records the seed task's frozen intent: the sha256 of the
current brief artifact's bytes (the brief at open, or the latest `intent_revised` brief, which
BBP already stores) and the ordered **canonical line list**: one record per line, `(section, D178
id, text)`, where the section is the line's heading in the brief (`always`, `never`, `example` or
`target`). The section is a field next to the id, not part of it, so every existing D178 reference
keeps its meaning. Two lines are the same only when all three fields match. No new schema
is needed. The seal fails closed if the seed task's brief changed after the Survey pass without
every added or changed line getting its own claim (step 3.1 is judged on the current brief).

**4. Land the seal.** `rusty_orch lens seal --task <task>-seed --repo R` re-runs step 3. It then
writes one commit, `baseline` plus the manifest's diffs, on the branch `seed/<task>` in the
experiment repo. It checks that the commit's protected tree equals the manifest, and prints the
commit id and the manifest digest. Nothing else changes in the repo. Nano opens the real task
with `bbp open --base <that commit>`.

**5. The real task.**
- Its `protected` covers `tests/frozen/**`, and its `suite:intent` profiles run those files. The
  `baseline` commit pins the files, and `profile_digest` pins the commands, so the suite is
  frozen at open (#600 §2).
- Builders can't alter the files: the host refuses `protected_path` (CL-79) and
  `base_test_changed` (D86).
- Design candidates must turn `suite:intent` green to be accepted (D30). This is intended.
- At **every** design-builder admission, orch checks that `baseline` is a sealed seed commit. Its
  protected tree must equal a seal manifest. Re-running `collect` per file over every file under
  `tests/frozen/**`, plus the whole-listing cross-check, must give exactly the sealed full listing
  of `(file, test id)` pairs, with no subtraction. The real task's **current** brief must equal the sealed intent: same
  brief sha256, or the same canonical line list (section, id and text for every line, in order). Any
  difference fails closed. A real task opened
  on an unsealed base gets no design builders.
- **Intent mismatch** is refused as `intent_unsealed`, a reason in orch's admission report, not a
  BBP code. The report lists every added, changed and removed line by section, D178 id and text. Removed
  lines count too, because their sealed tests still run in `suite:intent`.
- **`intent_revised` after admission.** BBP reopens the affected claims as usual (D59, D86).
  Builders already running finish their sessions. No new design builder is admitted until the
  line set matches a seal again. A real task's `baseline` is frozen, so it can't take new tests.
  The remedy is a new seed task on the revised intent, opened on the old seed commit (see
  Re-seed, step 3), then a new real task opened on its sealed commit. The old real task stays refused; Nano may close it. A
  revision that changes no line (same sections, ids and texts, say a wording fix outside the lines) still
  admits.
- The real task runs no Survey pass, because its lines are already covered in the seed task.

**6. The `--base` exclusion (host change, approved D~lel:1456:design-approved).** `bbp open --base` runs every frozen profile at
`baseline` and refuses `baseline_red` unless all pass (`rusty_bbp_host/src/baseline.rs`). The real
task's `suite:intent` profiles are red there by design. The flag: `bbp open --base REF
--baseline-skip suite:intent*`. The baseline report lists the skipped profiles, which puts them
in `baseline_digest`. A skipped profile must match `protected` test paths only. `suite:base`
and the build profiles still must be green. Approved as specified (D~lel:1456:design-approved, on D~lel:1456:seed-task-for-red-tests).

## Intent lens (D~lel:1456:intent-cli-suggestion)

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

## Nano's approval (D~lel:1456:design-approved, D~lel:1456:q72-orch-run-collection)

1. **This design**, including the `lens intent` CLI surface and the `survey` config entry:
   approved as written (D~lel:1456:design-approved).
2. **The seed-task surfaces**, `bbp open --base --baseline-skip` with its baseline-report field
   and `rusty_orch lens seal`: approved as specified (D~lel:1456:design-approved, on D~lel:1456:seed-task-for-red-tests).
3. **Q72, collection proof**: orch runs `survey.collect` itself, with no schema change (D~lel:1456:q72-orch-run-collection).

Review, merge, paid-run (D134) and deployment gates are unchanged.

## Build slices

1. `orch-lens`: `survey` config parse + validation, claim-shape check, cap. Pure, unit tested.
2. `rusty_orch lens run` Survey pass: intent-line enumeration, the per-line once-per-task check
   against BBP, meter wiring.
   Test against a scripted provider (no paid API).
3. `rusty_orch lens intent`: context assembly, suggestion parse, printed line. Scripted-provider
   test; golden for the printed command.
4. `lenses/survey.md` and `lenses/intent.md` prompts (#1123 style).
5. `rusty_orch lens seal` (seal check, collection, the seed commit) and the host's
   `--baseline-skip`, after Nano approves those surfaces.

# #1320 follow-up: critics judge built code, and a run always produces something (approved by Nano 2026-12-16, D1147)

Author: Claude, 2026-12-16. Status: **approved by Nano on 2026-12-16** (D25; D1147, with his §7 answers D1148 to D1151).
Cards: #1320 (first dedup run, Done), #1761 (repeat votes, = Q56), #1806 (run scripts),
#1807 (holdout safety crash), #600 (dedup experiment). Related, not overlapping: #1322
(Judge v0), #1238 (golden set), #1397 (calibration), #596 (value scheduling).

## 0. Why

The first dedup run (task `dedup-1320`, 2026-12-14) ended with nothing. It had three
idea slots; one posted nothing, so two design claims were proposed. The lenses dropped
both on paper, voting on the claim text before anything was built. One was reopened
once (D1101), built by one Claude builder, and dropped again. Nano chose "Stop and
record" (Q1009 is still open in the log).

Nano, 2026-12-16, voice: "the intent is typically to build something. not to poo poo
everything and come back with nothing." and "at the end of it, the intent is not to
come out with just a no. The intent is to produce something. and to work through what
is the best something to produce."

This draft does three things:

1. Lenses judge a design only after it is built (section 1).
2. Critics rank candidates and say how to fix them, instead of only voting (section 2).
3. A run that drops every candidate revises the best one or asks for new ideas, and
   it ends with the best built candidate in front of Nano, never with nothing
   (section 3).

It also widens the idea pool (section 4), sets out the repeat-vote options (Q56,
section 5), and lists the four fixes Nano approved (section 6).

## 1. Build first, then judge

**Today.** The #1320 run scripts ran the lens loop on the design claims before any
builder ran. A design could be dropped on paper alone. That order came from the run
scripts, not from a decision: the approved #600 design (D66, section 4.1) already has
orch admit a builder for every open design claim, and its end-to-end test is "intent
→ 3 designs → 3 builders → runs → one accepted claim".

**Proposed.**
- orch admits one builder per design claim as soon as it is proposed (D66 section 4.1,
  `builders_per_claim` 1).
- The Adversary and Operator review a design claim only once its candidate has a runner
  `test_report`. A claim whose builder attempts run out with no candidate is reviewed
  on paper, and the review says that no build exists.
- What a reviewer is shown, beyond D8's claim, evidence and dependencies: the
  candidate's diff, the visible `suite:*` report, the holdout per-profile pass and fail
  counts (the summary artifact only, `holdout.rs` `summary`, #597 2.2) and the erosion
  report. Never a holdout or golden test body or log (D37, D261).

**Code it touches** (orch only, no BBP change):
- The review gate in `orch-lens/src/schedule.rs` (today D7: "attacks start only once
  several candidates exist") gains "and this candidate has a `test_report`".
- `attack_ready` compares a candidate only with built siblings. Otherwise one sibling
  whose builder never stores a candidate blocks every review.
- The builder loop D66 section 8 approved (the orch `Builder` job kind) runs inside
  `lens run`. Today builders are started by the run scripts (`rusty_orch builder run`).

**Why it is enough on its own for much of #1320.** A drop still needs a score of -8 or
less, at least 2 counter authors and one counter that is not opinion (addendum). A
failing executed report blocks acceptance but cannot drop a claim alone. A dropped
claim reopens by evidence when a support item cites a passed report, so a later passing
build can bring a design back without a human (addendum, reopen by evidence).

## 2. Critics rank and fix

- The Adversary and Operator prompts (Factory `lenses/`) ask for one more thing on
  every Counter: a concrete fix ("what change would make this pass"), in the note text.
- When a question has more than one built candidate, each reviewer's informed pass
  names the candidate it would build on and why, in its note.
- Prompt wording only. orch does not enforce it: a parse rule would turn every reply
  without a fix into a refusal, which counts toward REFUSAL_CAP 3 (#2149, D378) and can
  halt the run. BBP has no ranking record, so the ranking lives in note text and the
  read-back report collects it.
- Precedent: D151, where Nano approved reviewer wording himself.

## 3. No run ends with nothing

When a question has no live candidate and nothing in flight, orch does this, in order:

1. **Revise the best one.** It takes the least-bad dropped candidate (highest score,
   then most passing profiles, then newest) and asks the architect that proposed it
   for a revision. The revision is a **new design claim** with
   `supersedes: <dropped claim>`, the critics' fix notes in `refs`, and the same
   `answers`. It is built and judged like any other claim. A new claim is used because
   BBP refuses a claim that depends on a dropped one (`dep_closed`, addendum CL-33),
   while `supersedes` is allowed whatever the old claim's status and takes effect only
   when the revision is accepted (C-R3). Bounded by `revision_rounds` (default 2).
2. **Fresh ideas.** When the revision rounds are spent, one fresh proposal round runs
   with every critic note so far as context, the rebel included (D7).
3. **The best available goes to Nano.** If the run's budget or rounds end with nothing
   accepted, the read-back report names the best built candidate (same order as step
   1), with its passing and failing profiles and the critics' open fix notes. It goes
   to Nano as a decision card: choose it (C-R8, with its faults on record), send it
   back for one more revision, or stop and record. It is not a BBP escalation (a
   dropped claim never escalates, and a new escalation reason would be a BBP schema
   change).

**Limits that stay.**
- A failing holdout still blocks automatic acceptance (D30, addendum G1).
- The D155 and D158 grounding audits still apply to every drop.
- D159 (one human reopen per candidate) is about Nano rescuing a candidate for D143
  criterion 3. A revision is a new claim, so it is outside D159's letter, but it does
  the same job: giving a dropped idea another try. This draft treats revisions as
  orch's own step, bounded by `revision_rounds`, and leaves Nano's reopen rule as is.
- The stuck rule (6 scoring items that move the score by 2 or less escalate the
  claim) can trip during revision rounds. The round bounds count that in.

**Ask-first item.** `revision_rounds` used, and a pending fresh round, are new fields
in orch's persisted lens state (`rusty_orch/src/lens/run.rs` `load_state`), so this is
an orch-store record change (D378). It is named here for approval with the design.

## 4. A bigger idea pool

**Today.** Each question gets 3 blind slots: 2 proposers and the rebel
(1123-lens-prompts.md; `ORDINARY = 2` in `schedule.rs`; `config.rs` needs two distinct
proposers plus a rebel). A failed ordinary slot moves to an unused provider or is
skipped. Only the rebel gets a second try (REBEL_TRIES 2). D149 rejected a
same-provider retry as option (c) and said it goes to Nano if the prompt fix did not
hold. Since then slots were lost to an empty Qwen reply (smoke-4), a missing `answers`
field (smoke-5, D156), and one silent slot in #1320.

**Proposed.**
- `proposal_slots` becomes config, default 4: 3 proposers and the rebel.
- An **empty or failed** reply (no content, HTTP 5xx, bad JSON) is retried once on the
  same provider before the slot moves. A **refused** reply (the board rejects the
  content) is never retried on the same provider (D378). REFUSAL_CAP 3 still applies.
- Spend: each extra design is one more Claude builder session. The #1320 run used 21
  of 150 calls and $12.69 of shadow spend. `1124-spend-estimate.md` is redone with the
  new numbers before any run, and every run keeps its own spend approval.

## 5. Repeat votes (#1761, Q56)

One lens can score more than once on one claim: a blind pass, a look-harder pass and an
informed pass. In #1320 repeat votes inflated the score but did not change the verdict.
In smoke-2 they decided it: counting a lens's latest vote only still dropped the claim
(-8), counting its first only kept it (+10). Building first (section 1) adds a new
reason for a second vote: a new build is new evidence.

| Option | Where | What it means |
|---|---|---|
| a) Leave it | none | Every pass counts (today, Q56's interim choice) |
| b) Latest vote per lens per claim epoch | BBP scoring rule (ask-first) | A lens's newer vote replaces its older one |
| c) One pass per lens per candidate build | orch scheduler | Fewer votes, but an old vote keeps counting after a new build, because BBP starts an epoch only on a reopen |
| d) First vote only | BBP scoring rule (ask-first) | Blind judgment counts; later passes are notes only |

**Recommended: b.** With build-first judging, a lens should be able to change its mind
when a new build arrives, and only BBP can make the old vote stop counting. orch alone
(c) cannot.

## 6. The four fixes Nano approved

1. **Holdout safety crash (#1807).** `safety.py` crashes when the app reports no
   duplicate groups. No Claude session reads or edits holdout test bodies (D261), and
   nobody edits a test body by hand (1236 design section 6). So the fix is a repair mode
   in `1236/holdout_gen.py`: the local author model rewrites only `safety.py`, given a
   one-line defect, the Qwen reviewer leak-reviews it, and the other three files and
   the profile set stay byte-identical. Nano runs it on BaileyAi, spot-checks the new
   file and records the new digest: `1320/1807-repair-safety.md`.
2. **Repeat votes (#1761).** Design-first, section 5. Nothing changes until Nano picks.
3. **Run scripts (#1806).** The stage-1 run, resume and dry-freeze scripts exist only
   in `~/run-1320-preflight/draft/` on BaileyAi. A paste-ready prompt for Claude Code on
   BaileyAi commits them with three bugs fixed and an offline test:
   `1320/1806-commit-run-scripts-prompt.md`.
4. **Per-case golden results.** `bbp golden-run` already writes a `FAIL <case>: why`
   line per case, into the host-only holdout log
   (`<bbp dir>/holdout-logs/<sha256(task)>/run-N.log`). Lenses see only the summary,
   by design. The fix is a read-back step for Nano in the run scripts (folded into
   #1806) and a command to read the 2026-12-14 run now (in the #1806 file, section 1).

## 7. What needs Nano

- **Q-A (Q1024). Should lenses judge a design only after it is built?**
  a) yes: build every design, then review it with the diff, suite results and holdout
  counts; b) keep paper votes, but no paper drop before a build exists.
  *Recommend a.* It matches what D66 approved, and paper drops are what ended #1320.
- **Q-B (Q1025). When every candidate drops, what does a run do?**
  a) up to 2 revision rounds, then one fresh proposal round, then the best built
  candidate comes to you with its faults; b) revisions only, then stop and record;
  c) stop and record (today). *Recommend a.* It needs the orch-store state change in
  section 3. It also settles Q1009 and the all-dropped question D157 left open.
- **Q-C (Q1026). How many design ideas per question, and should a failed one be retried?**
  a) 3 proposers and the rebel, with one retry on an empty or failed reply;
  b) 5 slots with that retry; c) keep today's 3 slots, no retry.
  *Recommend a.* It gets most of the gain for one extra builder session per question.
  It reverses D149's rejected option (c) for empty or failed replies only.
- **Q-D (Q56). How should repeat votes count (Q56, #1761)?** Options in section 5.
  *Recommend b*, which is a BBP scoring change and so ask-first.

Approving the design as a whole (D25) covers sections 1 to 4 as written. The reviewer
wording in section 2 is shown to Nano with the Factory prompt PR, as D151 did.

## 8. Changes this needs, once approved

1. **orch:** the review gate and built-siblings comparison (section 1); the builder loop
   inside `lens run` (D66 section 8, already approved); the no-empty-run steps and their
   persisted state (section 3, orch-store record, ask-first); `proposal_slots` and the
   empty-reply retry (section 4).
2. **Factory prompts:** Adversary and Operator fix notes and ranking (section 2); the
   architect's revision prompt (section 3).
3. **BBP:** only if Q-D picks b or d (a scoring rule, ask-first). Nothing else.
4. **Host:** none. The #1807 repair and #1806 commit are Nano's runs on BaileyAi.

No card is added until Nano approves. The backlog has no card for build-first judging,
revisions or the idea pool (checked 2026-12-16; #1760, #1761, #1806, #1807 are the
backlog). Added on approval, each linked to #600 and #1320: #1848 (section 1, build
first), #1849 (section 3, no run ends with nothing, with the section 2 prompts) and
#1850 (section 4, four slots and the retry); #1761 carries Q56 b (section 5).

## 9. Tests (to write with the code)

- A design claim is not reviewed before its candidate has a `test_report`; a claim
  whose builder attempts ran out is reviewed on paper with that stated.
- An unbuilt sibling does not block review of a built one.
- With every candidate dropped: a revision claim is posted with `supersedes` and the fix
  notes in `refs`; after `revision_rounds`, one fresh round runs; after that, the
  read-back names the best built candidate and nothing else is scheduled.
- The persisted state survives a resume mid-revision (no second revision for the same
  round).
- An empty reply is retried once on the same provider; a refused reply is not.
- `proposal_slots` 4 gives four blind proposals, one of them the rebel.

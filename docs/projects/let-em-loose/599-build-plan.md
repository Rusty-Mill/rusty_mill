# #599 build plan: lessons, track records, maintenance, decision replay

Status: build plan, 2026-11-04, after one Goldfish review pass (12 findings, folded in below). The approved design (`599-gaps-design.md`, posted
2026-11-02 in project files) is no longer available; this plan rebuilds it from
what survives: card #599's design comment, Nano's Q1–Q4 answers on the card, and
DECISIONS D53 and D58. Where this plan fills a gap the design left, it says so
and marks it **[filled]**. The design's approval (D58) covers the commands,
tables and port named there; nothing here adds to that list.

Consumers: #722 (hash-chained claim log) reuses `claim_history` and the track
records, so both live in libraries, not in a CLI.

## Ownership

| Piece | Owner | Why |
|---|---|---|
| `claim_history`, `Step`, `Rule` | BBP (`rusty_bbp`) | Pure fold over the log; the log is BBP's. |
| `bbp why --claim` | BBP host | Reads the store; prints JSON. |
| Track records (`lens_record`) | orch (`orch-lens` rule, `orch-store` table) | Jobs, blind passes and lenses are orch's. |
| Lessons (`rusty_orch lessons`, `lesson_written`) | orch | orch decides what a lesson is and writes it. |
| Lesson storage and search | remind-me | No change (D58): written over its HTTP add route. |
| Watcher (`rusty_orch watch`, `Watch` port, `watch_finding`) | orch | Posts claims into BBP tasks. |
| `canary` run on a released ref | BBP host | Runs a profile against a ref; the result is a report like any other. |

## 1. Decision replay (PR 1)

### `rusty_bbp::history`

`claim_history(task, events, claim, at) -> Option<History>`. Pure: no I/O, no
clock. Folds `TaskState` event by event (the same `apply` the store uses) and
records a `Step` for each event that changed the claim. `None` when the claim
was not posted by `at`. See `crates/libs/protocol/rusty_bbp/src/history.rs`.

- `History { claim, author, body: ClaimBody, steps }`: the whole body, so
  lessons get domains and `answers` without a second read.
- `Step { rev, change, status, score, confidence, epoch }`, the claim just
  after the event. `confidence` is for JSON readers; no rule reads it.
- `Change`: `Posted`, `Evidence { msg, author, kind, direction, delta,
  scoring, refs }` (`scoring` as appended; a later reopen can wake it),
  `Status { from, rule, woke, holdout }` (`woke`: the items a reopen made
  scoring in its new epoch; `holdout`: the `Report` still speaking for the
  current code when the status changed, under the suite and tested tree of
  that moment), `Failing { profiles, candidate }` (the current candidate
  the set is on), `Candidate { candidate }` (a build candidate became
  current), `Report { report, candidate, passed, failed }` (a final holdout
  report under the task's holdout suite on the current code's tested tree,
  not a runner error).
- `Rule`: `AcceptLine { accept_at, support_authors, min_authors }`,
  `DropLine { drop_at, counter_authors, min_authors }`, `Human { accept }`,
  `Choose { question }`, `Escalation`, `Reopen`, `Void { by }`,
  `Superseded { by }`.

Steps come from the claim's message, its evidence messages, `claim_failing`,
the status events naming it, each build candidate that becomes current, and
each final holdout report on the current code. Budget, run-debit and
action-mark events change no score or status and make no step. The fields
after `scoring`, `from, rule` and `profiles` were added by D112.

Rule attribution, from the log alone (no log change, D58). Every human
command ends with its `op_accepted` (engine.rs), so the events between two of
them are one command:

- An accept or drop is `Human` only if its command decided that outcome on
  that claim. A human reopen that the line then settles in the same command
  is the line's (Goldfish B1).
- A command that decided accept on one candidate of a question and drop on
  another is a `Choose`, both sides. A `choose` with no other live candidate
  writes only the accept and reads as a decide (Goldfish B2).
- Escalate, reopen, void and supersede carry their cause in the event.

`--at REV` stops the fold after that rev: the claim as it stood then.

### `bbp why --claim ID [--at REV]`

`bbp why --dir D (--task T | T) --claim ID [--at REV]` prints the `History` as
one line of JSON. `--claim` and `--turn` are exclusive. Unknown claim and
non-claims tasks are errors naming the cause. The turn replay is unchanged.

Tests: accept line, drop line, human decide, choose, reopen by evidence,
escalation, supersede, `--at` truncation, non-scoring evidence, unknown claim.

Action marks (D288): each `claim_acting` on the claim is an `Acting { mark,
reference }` step and its `claim_action_result` an `ActionResult { mark,
outcome }` step, read-only like D112's steps. The result reaches its claim
through the mark. No wall time is shown: the revert lesson (§3) times a revert
from git.

## 2. Track records

Informational only (D29, Q2): never a weight. Replaces #594's unimplemented
counts with `orch-store` table `lens_record`.

Scoring rule (`orch-lens::record`), per lens. Revised after the Goldfish
review (B3, S1–S4):

- A scoring job is a blind `Slot::Review` pass. Its direction is the net sign
  of its items; a mixed pass is unscored. `Propose`/`Rebel` post claims and do
  not score. `LookHarder` is a second blind job; it counts, since skipping it
  would otherwise be free. `Skipped` (infra) leaves the denominator.
- The denominator is blind review jobs assigned, so a job the lens answers
  with nothing counts as 0.
- A job scores on the claim's **latest** settlement, recomputed each fold:
  `Accepted` or `Dropped`. `Void` (a dep closed) and `Superseded` have no
  right direction and leave both the scored count and the denominator.
  Open and escalated claims are pending.
- **Leave-one-out.** `contested`, `upset` and the outcome are judged with the
  job's own items removed. If removing them would change whether the claim
  crossed its line, the job was pivotal and is unscored: a lens cannot earn
  by causing the outcome it bet on.
- Right is `+w`, wrong is `−w`, no post is 0. Points do not depend on strength.
- `w = 1 + contested + 2·upset` (1 to 4). `contested`: other authors' scoring
  items in both directions at settlement. `upset`: the score just before the
  job, without its own items, was non-zero and its sign is against the
  outcome. Score 0 has no tide.
- With `w` and the outcome independent of the job's own direction, a random
  direction nets 0 in expectation; safe bets earn 1 each.
- Report: `points`, `assigned`, `scored`, `pending`, `calibration_due` once
  `scored ≥ 20` (Q2).
- Replaces the `aligned`/`misaligned` counts in `orch-lens/src/record.rs`
  (whose `Void` counted as a counter win). `found_problems`,
  `found_nothing_twice` and `refused` stay as reported counts. The lens's one
  line becomes `record: P points over N blind reviews (S scored)`.

`claim_history` supplies "score just before the post" and "contested at
settlement" for each job.

As built (D93, D92):

- `lens run` saves each blind `Review` and `LookHarder` job it answers to
  orch-store `lens_record` (`lens-records.mmap`): board, lens, claim, epoch,
  kind and the message ids it posted. A reply the protocol refused is saved
  with no items, so refusing isn't free; a job no provider answered isn't
  saved. Points are computed whenever the record is read
  (`orch-lens::record::tallies`), from these rows and each claim's
  `bbp why --claim` history, and never stored.
- **Pivotal jobs (D93).** Leave-one-out applies only to the accept and drop
  lines. A pivotal job is scored against ground truth where the claim has
  one, and is otherwise unscored and counted as pivotal. A human `decide`
  or `choose` settlement is never pivotal, and a later Nano reversal is
  just the latest settlement.
- **Ground truth.** Only a `golden:` set counts (Nano signs it off;
  `holdout:` profiles are model-written). The weight `w` is unchanged, with
  `upset` judged against the truth. There's no shadow-run source yet: its
  expected producer is #598's approved `shadow:` profile kind (D62).
- **Rows before state.** A job's row is saved before the scheduler state,
  and saving the same job again unions its items, so a job rerun after a
  crash keeps every item it posted. A post that fails partway keeps the
  ids that were answered; one whose answer was lost marks the job
  `unsure`, and an unsure job is never scored (pivotal on a line).
  Before its first post, or its empty row, a job's row is saved `pending`;
  the save after clears it. A pending row is scored like an unsure one, and a
  second write-ahead over it marks the job `unsure`, since the first
  attempt may have posted under ids nobody knows.
- **Settlement.** The latest status step that changed the status; an
  escalation that leaves a claim accepted settles nothing.
- **History fields (D112).** The record reads each line's `min_authors`,
  the items each reopen woke, and golden truth from the `Report` the line
  settlement names in `holdout` (any golden profile failed: drop was right;
  all passed: accept was right). A job whose items cite that report gets no truth from it. This
  ends D92's four interim limits; a history without `min_authors` (an older
  `bbp`) is refused, not read conservatively.
- The lens sees `record: P points over N blind reviews (S scored, V
  pivotal)`. `rusty_orch lens record` (D111, PR #1533) prints the per-lens report.

## 3. Lessons

A lesson is a fact read from the log, not a model's judgment. Three triggers:

1. A candidate (a claim that answers a question) dropped by the drop line with
   executed counter evidence.
2. An accepted claim reverted within 14 days. **[filled]** The log has no wall
   time, so orch supplies the revert: a merged change for the claim reverted on
   the forge, timed from the merge receipt.
3. A human `choose` (`Rule::Choose` on the dropped siblings' histories).

`rusty_orch lessons --task T` writes each new lesson to remind-me as a
`learning` from a fixed template, with `project`, tags (`lesson`, trigger,
domains) and metadata (task, claim, trigger, rev). Sensitive when the claim's
data class is. `lesson_written (task, claim, trigger)` makes writing
idempotent. Written automatically; Nano deletes unwanted ones (Q1).

Before building, verify that remind-me's HTTP add route carries `project`
(D58); if it does not, stop and flag the additive fix.

The research lens finds lessons by remind-me search over the domains and cites
them as `cited` evidence (weight 2): a lesson informs and never decides.

As built (D286-D289):

- `rusty_orch lessons --bbp B --dir D --task T --state S --config C
  --repo-path P [--remind-me URL]` reads the claim ids from `bbp claims` and
  each history from `bbp why --claim`. The pure rules are in
  `orch_lens::lesson`.
- `drop-line` fires on a candidate's `Status` step into `Dropped` under
  `DropLine`, when executed counter evidence counted in that epoch: appended
  scoring in it, or woken into it by a reopen. `choose` fires on a `Status`
  step into `Dropped` under `Choose`. `revert` reads each done action mark's
  reference from the D288 steps, resolves it with `git rev-parse --verify
  <ref>^{commit}`, and finds the revert with `git log --fixed-strings
  --grep "This reverts commit <sha>"`. The grep only narrows: a candidate counts
  only when its message has the marker as a whole line (`This reverts commit
  <sha>.`, or `…, reversing` for a merge) and it descends from the merge
  (`git merge-base --is-ancestor`), so a mere mention is never a revert. The
  earliest true revert within 14 days by committer dates fires. A reference that doesn't resolve is reported `skipped`.
- One lesson per (task, claim, trigger), at the rev of the step that fired
  it. It is sensitive when the highest class of the claim's domains, raised
  by its stored taint, is `sensitive`.
- Template: `Lesson (<trigger>): task <T> claim msg:<N> "<first line, at most
  200 chars>" <sentence>. Domains: <d1, d2>.` Sent as `memory_type:
  learning`, `project: let-em-loose`, `source: rusty_orch`, with tags `lesson`,
  the trigger, each domain and `lesson:<T>:<I>:<N>:<trigger>`, and metadata
  task, `task_instance`, claim, trigger, rev and `lesson_key`. `<I>` is a
  16-hex-digit FNV-1a-64 of the canonical BBP directory and the task, so two
  directories with the same task name never confirm each other's lesson;
  the path is never sent.
- orch-store `lessons.mmap` (`LessonRecord::v1`): a row is `pending` before
  any request byte is sent, then `unsent` (the request provably never left:
  URL, connect or socket setup failed; sent again next run) or `written`
  with its memory id. Any failure after the first byte leaves it `pending`:
  looked up by its exact key tag next run, never resent. One match is
  recorded; none is `unsure`; more than one fails closed.
- Each lesson prints one JSON line (`written`, `already`, `found`, `unsure`,
  `unsent`, `failed` or `skipped`); the command exits 1 when any is
  `unsure`, `unsent` or `failed`.
- The client speaks plain http to a loopback host only (D289, Q76). The
  token comes only from env `REMIND_ME_TOKEN`, and redirects are not
  followed.

## 4. Maintenance watcher

`rusty_orch watch --factory DIR --bbp-dir DIR [--bbp PATH] [--app NAME]
[--dry-run]` (`crates/apps/rusty_orch/crates/rusty_orch/src/watch.rs`) runs
daily on the BBP host (BaileyAi, D53; deploying is a separate step). It reads
`factory/apps/<app>.json` (D80) and `factory/watched-versions.json`
(`{ "rust": "1.99.0" }`; absent means nothing watched).

- Adapters (the `Watch` port), all CLI calls with no new crates:
  - `cargo-deny`: one finding per advisory and package, and one per yanked
    crate version.
  - `cargo-update`: one finding for the whole `cargo update --dry-run` set,
    keyed by its digest. One `cargo update` takes them all, and a finding per
    crate would post hundreds of claims.
  - `toolchain`: the app's `rust-toolchain.toml` channel against the watched
    Rust version.
  - `canary`: a re-run of `profile` on `released_ref`. As built (D217):
    `bbp canary --dir --task --repo-path --work --ref --profile` runs the
    named profile from the task's frozen set on a clean sandboxed checkout
    (the #598 baseline runner) and prints the report, writing nothing to the
    task. A red run is a finding keyed `canary:<sha>:<profile>` in slot
    `canary:<profile>`, domain `regression`; green posts nothing. No model is
    called, so it costs $0 and `watch_usd` isn't read yet.
    With `--budget-secs N` the run is refused, starting nothing, when the
    time left can't cover the wall limit plus 60s cleanup, up front and
    again after all setup, immediately before launch, so on Linux under
    normal scheduling the sandbox's group kill comes first (the 60s after it is a reserve for the
    report, not a bound); orch passes 3540 under its 3600s deadline.
- Findings are posted by the task's `watcher` role (D79) as low-stakes,
  reversible claims citing the brief. A claim needs a second author to
  accept, and a human still merges.
- **Posted once, through the approved `watch_finding` table (D83).** Each
  finding has a stable key and a slot, the thing it is about:

  | Finding | Key | Slot |
  |---|---|---|
  | Advisory | `advisory:<id>:<crate>` | the key |
  | Yanked crate | `yanked:<crate>:<version>` | the key |
  | Update set | `updates:<digest of the set>` | `updates` |
  | Toolchain | `toolchain:rust:<watched version>` | `toolchain:rust` |

  `watch_finding` (orch-store, `--state DIR`) keeps the key last posted and
  its claim for each app and slot.
  - The same key posts nothing, and the report gives the existing claim.
  - A new key in a slot that already has a claim posts a claim with
    `supersedes` naming the old one. Accepting the new claim retires the
    stale one. Examples: a new update set, or a new watched Rust.
  - An empty slot posts a new claim.

  Details that change under a key are reported in `detail` and never
  posted: an advisory's title or severity, or the app's current pin. The
  claim text comes from the key alone, so it never goes stale.

  A crash between the post and the table write is covered by writing the
  post down first:
  - Before a post is sent, its exact arguments are saved in the slot as
    pending. Once BBP answers, the claim replaces them.
  - The next run resends a pending post before anything else in that slot.
    BBP replays it if it landed (R15: same op, same bytes) or posts it now.
    Either way its claim becomes the slot's, so the next finding, even a
    different one, supersedes it instead of leaving it orphaned. A resend
    BBP checks and refuses never posted; it is dropped and reported. A
    refusal from before BBP's op lookup (authentication, assignment, mode,
    op conflict, a host error) can't tell, so the pending post is kept.
  - A post is identified by the app, the key and the slot's previous claim.
    The op id is a digest of all three, and every posted field comes from
    the key and that claim; `refs` cites the opening brief `art:1`.
  - A key that comes back after another (A, then B, then A) has a different
    previous claim, so it is a new op: a new claim that supersedes B, not a
    conflict with A's first post.
  - The toolchain channel is read as TOML (`[toolchain] channel`, basic or
    literal string, optional trailing comment on the header or value).
- An adapter that fails is reported in the JSON with its reason, the others
  still run, and the exit status is 1.

## 5. `rusty_orch lens why`

For one claim: the `bbp why --claim` history joined with orch's job records:
the job, lens, model and cost behind each evidence post.

As built (D216): `rusty_orch lens why --bbp --dir --task --claim --state
[--at]` prints the history as one JSON line; each evidence step a saved
`lens_record` job posted gains `job: {lens, epoch, look_harder, unsure}`.
Model and cost wait on Q67, since `lens_record` stores neither.

## PR order

1. BBP: `history` module + `bbp why --claim/--at`. Merged as #1483.
2. orch: the watcher with three adapters, plus the expert's D79 to D81 and Q17.
3. orch: track records, lessons and `lens why`. This waits for the #594 stack
   (#1467, #1479), which owns the lens run state these read. Lessons also wait
   on the remind-me HTTP `project` check (D58).
4. BBP host + orch: the canary run.

Out of scope: the Mill Board timeline (Q4: later), using track records as
weights (Q2), deployment.

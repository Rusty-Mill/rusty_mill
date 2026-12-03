# ADR-0021: The lens runner's pure core

- **Status:** Accepted (Let Em Loose #594 design rev 3, with #598/#599 answers)
- **Date:** 2026-11-03

## Decision

`orch-lens` holds everything the lens runner decides, with no I/O: the
`Model` port, the reply protocol, configuration checks, context assembly,
data classes, tiering, the money meter, the scheduler and track records.
The `rusty_orch lens` shell (a later PR) only reads the board, calls
providers and posts.

- **Rules are checks.** Blind first, look harder once, two proposers plus
  a rebel before any attack, no jobs on a sole candidate, fair attacks and
  "agreement costs evidence" are enforced by the scheduler and by `parse`,
  not by prompt text. Proposal state is per question, so config refuses
  more than one proposing lens.
- **Data classes replace `sensitive_domains`** (#598 2.2). Providers declare
  `max_class`; CLI (cloud) providers default to and cannot exceed
  `internal`, the HTTP adapter (local only) defaults to `sensitive`. Items
  above a provider's clearance never enter its context, and a claim above
  every clearance gets no job.
- **Money is integer micro-dollars** with reserve-before-call, so parallel
  jobs cannot pass a ceiling. Every provider needs a `price` block (0 is
  allowed, missing is not). The experiment ceiling stops paid calls only;
  task spend and call ceilings stop the task. One meter holds a whole
  experiment, every task's settled and reserved spend, so tasks cannot
  overspend the experiment together; reservations bound the worst case
  (a token per prompt byte plus framing, at the dearer input rate).
  That bound holds only if the provider honours it, and no v0 adapter can
  promise that before a call (CLI agent loops, chat-template tokens), so
  config refuses any nonzero rate: v0 runs flat-rate subscriptions and
  local models, and the meter waits for a provider with a pre-call bound.
- **A question** is an open claim with the domain `question` and no
  `answers`. BBP has no question flag, so orch reads it from the domain the
  intent gives it.
- The reply protocol is one JSON object `{"posts": [...]}` with the fields
  of the host's `post` tool, strictly checked.
- **Policies (#596, D36).** A round's jobs pass through a run `Policy`
  after the rules above: `EventDriven` runs them all in schedule order,
  `ValueDriven` runs only the jobs of the top N claims by the integer
  value score (`orch_lens::value`), aged by rounds waited so none
  starves, and never a claim worth 0. `round` drops any picked job that
  was not scheduled, so a policy cannot bypass a rule. An optional shadow
  policy's pick is reported, not run.

## Consequences

- The track record is informational only (#599 Q2).
- Persisting runner state and reservations, the breaker (observe-only,
  #598 Q4), lessons (#599) and the `task_paused` host write wait for the
  shell and the #598 host changes.
- The value score reads only the card and the runner's in-flight jobs; a
  claim counts as unbuilt while `Card::current` is `None`, which is also
  what a lens that cannot read the candidate sees. The in-flight term is 0
  while `round` runs one job at a time. The shadow report carries job
  keys only; per-claim values for weight tuning come with the shadow
  records.
- `lens run --policy`/`--shadow` take `event` or `value:<N>` (lel:596:policy-flags); one
  instance of each lives for the run, so a value policy's aging is shared
  by every lens and forgotten at exit, like the breaker's window. With a
  shadow, each round saves a `ShadowRecord::v1` row (lel:596:shadow-record: what ran, what
  the shadow picked, every card's value) before the lens state, and a
  failed save ends the run. `lens shadow` reads them back as one JSON line
  of divergence counts and value percentiles (lel:596:lens-shadow-report). Question records
  come with "the board asks" (lel:596:question-records-slice-2).
- The board asks (#596 slice 2). `orch_lens::ask::gap` reads one gap per open
  claim from current-epoch scoring evidence, checked in a fixed order, first match
  wins (lel:596:gap-detection). `asks` routes it to a lens that lists the gap,
  follows the domain, did not author the claim, has done its blind pass and is not
  busy on it, rotating gaps per lens and moving providers that already answered
  that gap last (lel:596:gap-routing). An ask is an informed job in `Slot::Ask`,
  offered only to a policy whose `asks()` is true, and `round` still drops any job
  outside the offered set (lel:596:ask-slot). Each finished ask is saved as a
  `QuestionRecord::v1` row in `questions.mmap` after the round, and a failed save
  ends the run (lel:596:question-record). An ask is never repeated for the same
  claim, epoch, gap and lens (lel:596:asks-scope). The rotation needs every lens,
  so `View` carries the whole config beside the round's one-lens config.

# Open questions: millwright

Generated from remind-me on 2026-12-23 by `rusty-remind-me export --template questions --project millwright`; do not hand-edit.
Q1001 and up are global; lower numbers are this project's legacy numbers.

- [ ] Q1 (n): M7 premise in millwright QUESTIONS.md: the 2026-11-10 Mill Board audit capture ([memory id]) says a one-week Hermes Kanban pilot was agreed; QUESTIONS.md recommends dropping it, and the "no fourth executor" rule it once cited (LEL D20) was reopened on 2026-11-04 ([memory id]). Does the pilot go ahead? — interim: M7 stays open; no pilot work starts
- [ ] Q9 (n): Docs and memory disagree on Mill Board order. board-improvements-order ([memory id]) holds design-note items 1 and 3 until G1/B1 closes, and project-status-order ([memory id]) puts project status after thread 4's G1 change, but items 1-3 merged or opened as PRs #1642, #1643, #1644 before any G1 change. The only source is a work log ([memory id]): Nano lifted the G1/B1 hold ("Let's get'er done"), with no message id. Which message holds that, so both rows can be updated? — interim: the merged PRs stand; one-change-per-system makes #1644 Mill Board's change in flight; the DECISIONS.md rows stand as written until the locator is found
- [ ] Q11 (n): Mill Board gap: card_close refuses started cards, so S0's last two Ledger/Conflux cards (#928, #847, claimed) could not be closed by the agent; Nano moved both to Done himself. Should the board let a gate holder close a claimed card? — interim: no code change; a Mill Board design question for Nano
- [ ] L3 (n): Is the smoke run (one toy claim, local model, no builders, no spend) the first target, ahead of the full experiment? — recommend: Yes.
- [ ] L4 (n): Approve the first live run and its spend ceiling? Today's rule is flat-rate subscriptions and local models only. — recommend: Flat-rate and local only for the first run; revisit paid calls after it.
- [ ] L5 (y): Which credential lets the Claude CLI work inside the builder jail, which is meant to hold no secrets? This blocks the builder work. — recommend: Nano's call. Simplest: a subscription login on a dedicated account used only by this jail.
- [ ] L6 (n): Accept a first experiment run that launches builders from the existing Codex container, adding jailed terminals afterwards? — recommend: Yes. It takes most of the second milestone off the critical path.
- [ ] L10 (n): Sign the golden set once it is drafted? Agreed 2026-11-04; no draft exists yet. — recommend: Nothing to do until the draft arrives.
- [ ] L11 (n): Update the project's docs, which list "agents merging PRs" as a non-goal, when the new merge rule takes effect? — recommend: Yes, in the same change that lifts the rule.
- [ ] M6 (n): Where do the evidence gates live? — recommend: In Let Em Loose. Do not build richer gate machinery into Mill Board's columns.
- [ ] M7 (n): Drop the Hermes Kanban pilot agreed in the 2026-11-10 Mill Board audit? — recommend: Yes. One executor fewer to keep honest. ("No fourth executor" is Let Em Loose D20, which Nano reopened for mux-hosted agents on 2026-11-04, so it is not by itself a reason.)
- [ ] R1 (n): Approve this order: (1) stop decisions and preferences going dormant, (2) storage behind one port plus a SQLite benchmark, (3) refinement as a background worker? Partly answered 2026-11-15: step 2 comes before any store change (DECISIONS.md remind-me-order). Step 3 is still open. — recommend: Yes.
- [ ] R2 (n): Which stores go in the benchmark? — recommend: The current engine, plain SQLite and Ledger's evidence store. Leave Kuzu and DuckDB out unless SQLite falls short.
- [ ] R3 (n): Is multimodal DB a product or a research vehicle? — recommend: A project in its own right. It returns as remind-me's store only if it wins the benchmark.
- [ ] R4 (n): Keep capturing full conversations, or gate what is stored? — recommend: Keep full capture, kept out of ranking. The originals are the evidence.
- [ ] R5 (n): Agent memory or personal knowledge hub? — recommend: Both, with one store: importers become external adapters; the core stays agent memory.
- [ ] R6 (n): Hold the knowledge pipeline until refinement is running again? — recommend: Yes.
- [ ] R7 (n): Which of Ledger's ideas are carried in: immutable originals with digests, idempotent writes, separate "true at" and "learned at" times, model output admitted only by policy, summaries rebuilt from facts? — recommend: All five, in that order of value.
- [ ] R8 (n): Commission a security review of the in-house OAuth server crate? remind-me is internet-facing. — recommend: Yes.
- [ ] R9 (n): Does the deployed server run the 11-tool core profile? — recommend: A check to run; not yet verified.
- [ ] P1 (y): Approve, change or reject the shorter MVP path that repo's own scope document proposes? — recommend: Approve it, then go smaller still for the first step (P2).
- [ ] P2 (n): Make the next pull request a live path: a real GitHub transport, a sync command and a repository query? Shell out to the `gh` CLI (no new dependency) or add a small HTTP client? — recommend: Yes, with `gh` first.
- [ ] P3 (n): Ratify the 14 decisions agents defaulted on Nano's behalf? — recommend: A 20-minute pass: keep, change or don't care for each.
- [ ] P4 (n): Write the threat model as single owner, local disk, read-only token, and drop the mid-flight revocation and leak-equivalence tests from the MVP gate? — recommend: Yes. Keep fail-closed sync and provenance.
- [ ] P5 (n): Collapse to the newer registry as the only model the CLI reads, and convert the two `.docx` fixtures to text so two dependencies can go? Both involve deletions. — recommend: Yes, after P2 proves the registry fills from live data.
- [ ] P6 (n): Replace the append-only status documents with one short current-state file, and retire the stale workflow file? — recommend: Yes.
- [ ] P7 (n): Portfolio Intelligence stays read-only, and a separate export job posts its findings into remind-me? — recommend: Yes.
- [ ] P8 (n): Make its registry the authority for project identity, with board and remind-me projects carrying the repository id? — recommend: Yes. The board has one project under two spellings today.
- [ ] P9 (n): Build Cargo impact analysis once, there, with Converge consuming it? — recommend: Yes.
- [ ] X4 (n): Converge Continuum: has the rebase and CI cost been measured? Finish the baseline, then trial Jujutsu with the merge queue for two weeks before building the kernel? — recommend: Measure first, then the trial.
- [ ] X5 (n): Communications: run one bounded real-model trial, write a one-page conclusion and close? — recommend: Yes. No optimisation or Protobuf arms.
- [ ] X6 (n): Archive rusty_tick once the board has migrated to its own store? — recommend: Yes, as already decided; confirm the timing.
- [x] Q10 → g1-roles-and-cloud-claude
<!-- remind-me sha256:29b43e7ab2cbb1f5d2bc107222172740b2090728fd3ba4d39be467963f6a09ec; verify: sed '$d' FILE | sha256sum -->

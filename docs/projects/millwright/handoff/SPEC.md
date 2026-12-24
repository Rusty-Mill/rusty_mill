# Millwright — spec index
Design chat: unknown (no single chat; harvested) · remind-me tag `millwright`
Harvested: 2026-11-12 @ 667b79ba2
Owner: Nano (`baileyrd`) — the person whose words count as `[stated]`
Tags: [stated] [default] [open].

Millwright is a programme label (DECISIONS.md, name), not a crate, repo or board project.
This pack only points; the expert opens the files below at call time.

| Subject | Source of truth | Expert |
|---|---|---|
| What it is, rules of engagement, what waits | `../README.md` | this one |
| Phases, milestone codes (G, B, R, L, P, S), gates, critical path, board plan | `../ROADMAP.md` | this one |
| Nano's decisions (generated) | `../DECISIONS.md` | this one |
| The expert's `[default]` decisions (generated) | `DECISIONS.md` | this one |
| Project priority tiers (current view of project-priorities) | `../PRIORITIES.md` | this one |
| Every open question, with recommendations (generated) | `../QUESTIONS.md` | this one |
| Answered questions from before the switch (frozen) | `../QUESTIONS-legacy.md`, `QUESTIONS-legacy.md` | this one |
| Agents, systems, what is off the main path | `../architecture.svg` | this one |
| Let Em Loose design (L-codes' content) | `docs/projects/let-em-loose/` | `let-em-loose-expert` |
| rusty_term, rusty_mux, conhost | `docs/projects/rusty_term/handoff/` | `rusty-term-expert` |
| Portfolio Intelligence design (P-codes' content) | its own repo, `docs/handoff/` | `portfolio-intelligence-expert` (that repo) |
| remind-me design (R-codes' content) | `rusty-remind-me` repo | none yet |
| Merge, review and contribution rules | `AGENTS.md`, `CONTRIBUTING.md` | none: they are the rules |

## Scope of `millwright-expert`
- In: which phase or gate a piece of work belongs to, which milestone code owns it,
  sequencing and dependencies, what waits until a later phase, whether a card fits the
  "committed work only" board, the one-change-in-flight rule.
- Out: any system's design. It routes those to the expert in the table and never answers
  for them.

## Recording decisions and questions
- The log is remind-me, project `millwright` (registered as `Millwright`; AGENTS.md
  "Decisions and questions"; Mill Board #1712). Decisions and questions are added there
  with `decision_ref: "next"` or `question_ref: "next"`; the expert does it
  (`.claude/agents/millwright-expert.md`).
- Three files are generated on the remind-me host and never hand-edited: change the log,
  regenerate, and commit the new file in a PR.
  - `../DECISIONS.md`: `rusty-remind-me export --template decisions --project millwright --except tag:default`.
    Only what Nano has stated or agreed; agents add no defaults to it.
  - `DECISIONS.md` (this folder): `rusty-remind-me export --template decisions --project millwright --only tag:default`.
    The `[default]` choices the expert makes: naming, file layout, wording, which milestone
    code a card is filed under when the roadmap already settles it.
  - `../QUESTIONS.md`: `rusty-remind-me export --template questions --project millwright`.
    One list for Nano and for questions threads raise (D1234); `OPEN_QUESTIONS.md` here
    only points to it.
- Each ends with a seal over its bytes; check it with `sed '$d' FILE | sha256sum` against
  the hash on the last line (CI: `.github/scripts/check_export_seals.sh`, rows in
  `docs/projects/packs.tsv`, whose last column holds the filter). A daily host timer
  (rusty-remind-me `scripts/check_export_drift.sh`) reports a file that has fallen behind
  the log; the expert then requests a regeneration.
- A question records its recommendation in `metadata.recommend` and, if not blocking, the
  interim choice in its text; work goes on. A question is closed by the deciding
  decision's `answers`, never by editing a file.
- Decisions are never edited: a change is a new decision that says `confirms D<n>` or
  `supersedes D<n>`. `[stated]` decisions need Nano's words and a pointer that counts
  (CLAUDE.md "Nano's answers: record once, reuse").
- Status marks on decisions live in `../ROADMAP.md`; what is not decided is in
  `../README.md` (D1236). Superseded decisions are hidden by the export. Answered questions
  from before the switch are frozen in the two QUESTIONS-legacy.md files.

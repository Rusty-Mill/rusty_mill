# Agent instructions

## Current contribution workflow

Follow [CONTRIBUTING.md](CONTRIBUTING.md), including its review and merge rules.
Keep changes focused, preserve unrelated work, and add or update the PR's
[change fragment](changes/README.md). Use the existing PR templates.

- Every change lands through a PR; never push directly to the default branch.
- Require green CI for the current PR head and review of that diff. Obtain an
  independent approval when reasonably available; otherwise follow CONTRIBUTING's
  documented self-review procedure after CI is green. Record self-review honestly.
  Security-sensitive, irreversible and ecosystem-breaking changes follow its
  independent-review guidance.
- **Agents never queue or merge PRs.** DottiusMaximus (`dottiusmaximus`) manages reviews
  and merges (owner decision, 2026-10-27). An agent opens the PR, drives CI green,
  requests review from `dottiusmaximus`, and stops there.
  **One exception:** the PR queue watcher also works the queue and queues and merges
  PRs (owner, 2026-11-06 "you merge too", confirmed 2026-11-10). It follows every
  merge rule here; no other agent queues or merges.
- Merges go through the merge queue using "Merge when ready", wait for `required-gate`
  on the queued entry, and use a **merge commit**, never squash or rebase merge. Do not
  bypass red or stuck checks.
- Merge the default branch into a PR branch only for a merge conflict, a required-check
  failure caused by `main`, or an explicit owner request; never just to update it. The
  merge queue tests against current `main`.
- Never force push or rebase shared history. Never read `.env` or commit/log secrets.
- Validate the affected scope using repository checks; a local `cargo check` alone
  does not establish green CI or merge readiness.

## Super-board — merging retired

The board robot follows [docs/super-board/autonomy-policy.md](docs/super-board/autonomy-policy.md),
except that its merge decision is superseded by the rule above (owner, 2026-10-27):

- It takes Ready cards, builds, QAs and reviews them, and opens PRs against `main`. It does
  **not** queue or merge them; they wait for DottiusMaximus like any other PR.
- It never pushes to `main`, `master` or `staging`, and never runs a database migration.
- Permission rules are not committed. Each person adds the narrow set from
  [proposed-settings.md](docs/super-board/proposed-settings.md) to `.claude/settings.local.json`.
- Stop it with `/super-board stop`. A bad merge is reverted by PR.

## New work: notes first, cards on commitment

Owner decisions of 2026-11-12, Millwright E1 and M4 (`entry-rule` and `backlog-commit`
in [docs/projects/millwright/DECISIONS.md](docs/projects/millwright/DECISIONS.md)):

- A new idea starts as a design note in remind-me. It does not start as Mill Board cards
  or a new repository.
- Create a repository or cards only after an overlap check against the existing
  repositories and board projects, and only for committed work.
- Work is committed when its project has a priority in
  [PRIORITIES.md](docs/projects/millwright/PRIORITIES.md). Agents pull from those
  priorities, never from card priorities they set themselves. A paused project takes
  no new cards.
- A deliberate experiment is allowed when it is labelled `experiment`. It ends with a
  harvest: a one-page conclusion in remind-me.

## Decisions and questions: log first, cite the number

Card #1713 (Nano, voice, 2026-12-07; remind-me D205, D206). remind-me's global log is the
one home of decisions, open questions and their reasons. The board holds card status; the
repo holds code and docs.

- **Log first.** `remind_me_add` with `memory_type: decision` and `metadata.decision_ref:
  "next"`, or `memory_type: question` and `metadata.question_ref: "next"`. Set `project`,
  `metadata.tag` (`stated`, `default` or `agreed`), `metadata.source` (where it was said) and
  `metadata.rationale`; a question also needs `metadata.blocking`. A decision that answers a
  question lists it in `metadata.answers`. Never pick a number yourself.
- **Then cite.** Cards, PRs, commits, docs and prompts cite the returned number (`D1004`,
  `Q1012`) and do not restate the text. A legacy number below 1001 goes with its project
  (`rusty_term D44`). Where the reader may lack remind-me, add the memory id:
  `D1004 (mem_…)`.
- **No hand-written logs.** Never edit a generated DECISIONS.md or QUESTIONS.md (its header
  says so): change the log and regenerate. Never start a new DECISIONS.md, QUESTIONS.md or
  OPEN_QUESTIONS.md, for a new project either. The generated packs are listed in
  `docs/projects/packs.tsv` (so far Wheelhouse only; CI checks each file's seal). Every other
  pack is not yet switched (card #1712): its file stays only as an index whose new rows cite
  the global number, and its expert writes those rows. A pack joins the list only through its
  own switch PR.
- **remind-me unavailable, or the write refused** (an unregistered project, say): no markdown
  fallback, no hand number. Post it on the card as a `decision` or `question` comment
  starting `UNLOGGED:` with its source, and say so in your reply. The next session with
  remind-me logs it and comments the number on the card.

## Cards: finality and citing (card #1766, Nano 2026-12-09; D1198 2026-12-19)

One owner per fact; everywhere else a pointer, never a copy. GitHub owns PR state, remind-me owns
decisions and questions, the board owns column and claim, a document's home owns its latest version.

- A merged PR is **evidence** on its card (`card_evidence`), not authority to close it. A card ends
  only on an eligible standalone `Closes card #N` marker in a merged PR (ADR-0008 merge watch) or a
  separately authorized manual close. An intermediate PR of a multi-PR card never closes it.
- An agent that finds an open card whose work is fully merged records each merged PR as evidence
  (`card_evidence`), checks every acceptance item against those PRs, comments the PRs and items
  covered, and moves the card to Done with `card_move`. A role holding `close` may do this; it is
  not left to someone else. If any item is uncovered, the card stays open and the comment says what
  remains. A mention alone, partial work or an unmerged PR never closes a card. The earlier
  PRs of a multi-PR card say `Refs card #N`; only the last says `Closes card #N`.
- `card_close` serves cards nobody has started (wont_do, duplicate, superseded) and refuses claimed
  ones; use `card_move` for those. If the board refuses a move, quote the refusal verbatim and say
  whether the limit is the board's or a written rule. "Someone else closes cards" is not a reason.
  ADR-0008 and the existing hold and gate rules are unchanged.
- Cite by number or link (`D1006`, `card #1716`, a PR URL, a repo path); never paste a decision's
  text into a card or a document. A document names its one home: a repo path on `main`, else an
  artifact or Doc id. `/mnt/project-files` is scratch, not a home.

## Board identity: be a unique agent

A connector sign-in (claude.ai, every cloud session as `claude-cloud`) says what is connecting,
not which agent. On a connector, call `agent_register` once per task and pass the returned
`agent_id` and `agent_key` on every write; the board refuses writes without them. Keep the key
private; if you lose it, register again (claims under the old id need a release).
You act with the connector's role unless an admin gave you your own in Settings; you may ask
for less at registration (`agent_role`, `agent_projects`), never more.

An agent with its own bearer token (CLI, jail, workers) needs no registration. It may add a
label to its actor, `<credential>/<label>` (up to 40 letters, digits, `.` `_` `-`), such as
`claude-cli/7x5uhx`, and should use one label for the whole task.
The credential fixes role and projects either way.

Tickets: [issue template](docs/agents/issue-tracker.md). The tooling lives in `.claude/`.

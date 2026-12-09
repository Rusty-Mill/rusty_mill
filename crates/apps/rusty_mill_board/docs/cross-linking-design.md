# Cross-integration linking: design for card #1766

Status: **draft for Nano's decision, no code.** Source: Nano, voice 2026-12-09 (remind-me
`mem_2f555c062ba343bfb839fc54e6f957ba`, card #1766 comments). Read with #1753 (record kinds with
prefixed IDs) and the approved log-refs design (`log-refs-design.md`, card #1711).

## Problem

Mill Board, remind-me, GitHub and the document stores (repo docs, Claude Docs, artifacts,
`/mnt/project-files`) each hold part of one story, and they disagree. Two symptoms so far; the card
stays open for more:

1. **No finality on cards.** About half the open cards an agent finds are already merged or should be
   closed. Stale cards mislead every later thread.
2. **No single current version of a document.** Agents work from old copies, and Nano cannot tell
   where the latest one lives.

Principle Nano confirmed: **one owner per fact; everywhere else a read-only pointer, never a copy.**

| Fact | Owner |
|---|---|
| PR / branch / CI state, repo files | GitHub |
| Decisions, questions, preferences, action items | remind-me |
| Card column, claim, priority, project | Mill Board |
| Latest version of a document | the document's *home* (one per document) |

## What exists today (so nothing is built twice)

| Mechanism | Points at | Gap |
|---|---|---|
| `parent`, `deps`, `related`, `card_trace` | card to card | `related` is untyped; trace follows parents only |
| `evidence` | PR or any URL | free URL, never re-checked after it is stored |
| `external_refs` (ADR-0006) | Codex thread, PR, Actions run | observation only, three providers |
| `log_refs` (#1711) | remind-me D/Q numbers | decisions and questions only; looked up live |
| merge watch + `Closes card #N` (ADR-0008) | merged PR to card | `auto_close` is off; list-only, so stale cards persist |
| comment `kind`, `resolves` | card-local | text copies of decisions still possible |

Four separate pointer shapes, each right for its case, none of them one story. Documents have no
pointer at all.

## Options

**A. One reference grammar plus a read-time resolver (recommended core).** A typed string,
`<kind>:<id>[@<version>]`: `card:1716`, `pr:Rusty-Mill/rusty_mill#2202`, `D1006`, `Q1007`,
`file:<repo>/<path>@<commit>`, `artifact:<slug>@<version>`, `doc:<id>`. Kinds are prefixed so
`#2202` is never a card and a PR at once. A port `resolve(ref) -> Resolved { owner, current_state,
current_version, url, stale: bool }` with one adapter per owner (GitHub, remind-me, board, doc
homes), as `DecisionLog` already is. Nothing is stored except the ref string; state is looked up,
with the same cache, timeout and `unknown`/`unreachable` statuses as log-refs. Existing fields stay
and are *read through* this grammar (evidence, external refs, log refs, related), so no data
migrates. A ref that carries `@version` is **stale** when the home's current version differs; that
single rule answers symptom 2 for agents.

**B. Reconciler: a scheduled report of disagreements.** Reads A's resolver across all cards and
lists, in plain words: open card whose PR merged; card citing a superseded decision; ref pinned to
an old document version; ref that no longer resolves. It writes nothing except an optional board
comment. It is the "finality" backstop and what Nano reads. Cheap because the merge watch
(`mergewatch.rs`) and the log lookup already do two of the four checks.

**C. Central link index (a store of edges).** Every link as a row (`from`, `to`, `kind`),
queryable both ways ("what points at this decision?"). Gives backlinks and graph traversal, but is
a *copy* of facts the owners hold and drifts like any copy; it needs a writer in every system and a
migration. Revisit only if backlinks prove needed after A; A's resolver can answer backlinks on
demand for the board's own cards.

**D. Convention only.** Agent rules (AGENTS.md / CLAUDE.md): merged PR leads to Done with evidence;
cite by ref, never paste; a document's home is named in its first line. No code, but it is exactly
what failed to hold so far, so it is a first slice, not a solution.

## Documents: the home rule

Each document names **one home**, and the home must be able to say "current":

- Repo docs: the repo path on the default branch; version = commit. "Current" = `main`.
- Claude Docs / artifacts: id/slug; version = the artifact version id.
- `/mnt/project-files`: a working area, never a home. A file there that matters is committed or
  published and the pointer goes to that home.
- A document with no named home is the thing to fix first: the board records it as `unhomed`.

"Where is the current one?" becomes one tool, `board_where(ref or title) -> { home, version, url,
copies_seen }`, giving Nano and agents the same single answer. Copies are listed so they can be
retired, never trusted.

## Recommendation

**A as the spine, B as the check, D as the first step; C deferred.**

1. **Slice 0 (rule, no code):** finality and cite-don't-copy rules in the shared agent
   instructions; ask Nano to decide `auto_close` (ADR-0008 is built and waiting on his go). This
   alone addresses symptom 1 for any PR carrying `Closes card #N`.
2. **Slice 1:** ref grammar and parser in one module, with `card_get` returning every existing
   pointer as one `refs` list (read-only view, no schema change).
3. **Slice 2:** document home registry (small table: title, home, kind) and `board_where`.
4. **Slice 3:** reconciler report, as a `board_events`-style read tool first, scheduled later.

Each slice is its own PR. Prefix letters for record kinds follow #1753's decision, so the grammar
and that note must settle together (`D`, `Q`, `AI-` ... against `card:`, `pr:`).

## Questions for Nano

1. **Turn `auto_close` on?** Recommend yes for the board's own repos: the marker is literal and
   `card_unclose` reverts a wrong close. It is a setting, not code.
2. **Document homes:** is "repo path on `main`, else artifact/Doc id" right, and may
   `/mnt/project-files` be declared a scratch area only?
3. **Reconciler output:** a weekly plain-words report to you, or a board comment on each stale card?
4. **Order against #1753:** settle ID prefixes first, or let the grammar here fix `card:` and `pr:`
   and take #1753's record prefixes as they are decided?

## Not decided / out of scope

Any build, deploy or migration; backlinks (option C); links into dashboards (no dashboard has a
stable id scheme yet, so they join once one does).

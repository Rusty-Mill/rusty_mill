# Wheelhouse: Portfolio Intelligence tab (design note, #1707)

Design note, with slice 0 findings folded in (2026-12-08). The view model (slice 1) merged as
#2215. Nano lifted the #1707 implementation hold himself on 2026-12-08 (his direct answer in a
Claude Code session; remind-me mem_4d0da94aaaea4aeab82f572b063031e9), recorded in
DECISIONS.md `pi-hold-lifted`. The plan approval is recorded in DECISIONS.md `pi-tab-plan`.
Questions with recommended defaults: [QUESTIONS.md](QUESTIONS.md), section "Portfolio
Intelligence tab" (PT2 to PT7 open; PT1 decided). Roadmap root: Mill Board #1014 (Portfolio Intelligence).

Contracts below were read in `baileyrd/portfolio_intelligence` at `541a9148` (main,
2026-12-07, after its #112 and #113): `contracts/v2/AGENT-QUERY.md`, `QUERIES.md`,
`WORKBENCH.md`, `docs/UI-PROPOSAL.md` and `docs/handoff/DECISIONS.md` (D127 to D135). Source
was read only: nothing was built, launched or run against live data. Slice 0 re-checked
them at `51a2f4d` with PI's expert: no drift in `contracts/v2`, corrections below;
PI has its own expert and decisions. (The first draft of this note read `4b9893e` and was
out of date; this revision corrects it.)

## What the tab is

A read-only Wheelhouse tab showing what Portfolio Intelligence (PI) already derives:
projects and repositories, activity and dormancy candidates, duplicate and consolidation
candidates, capabilities and claimed priorities, each with its evidence. PI keeps
discovery, analysis, recommendations and its store. Wheelhouse owns no data (charter),
reads through PI's existing CLI only (DECISIONS.md read-via-clients), and acts on nothing.

## What PI actually offers

Shipped source in PI main (merged is not the same as used: no live use is claimed here):

- **The workbench** is `portfolio-cli workbench ... OUTPUT_HTML`, which writes one
  self-contained HTML page with the `portfolio-workbench-v2` bundle (D107, D129) embedded.
  The bundle has optional sections: activity, knowledge, proposals, resume, evidence and
  whatif. **The bundle exists only embedded in that HTML.** No CLI command emits it as
  standalone JSON, and no standalone JSON contract is approved.
- **The loopback server** (U9, D127, D131, D134, D135, PR #113) is `portfolio-cli
  workbench-serve ... PORT`. It serves the same HTML page on `127.0.0.1`, rebuilt per
  `GET /`; every other path is 404. It requires a per-launch token (32 random bytes, HTTP
  Basic password) that the server prints once to stderr and never persists or logs. It is a
  page server, **not a JSON data API**.
- **Read CLI commands with JSON on stdout** (exit 0 complete, 2 partial, 1 error): `agent-query`
  and `registry-query` (`DATABASE REGISTRY_ID REQUEST_JSON POLICY_JSON [CONFIG_JSON
  DERIVED_JSON]`), plus narrower readers `knowledge-read`, `memory-read`, `evidence-read`,
  `priorities-report` and `resume`, each over its own contract and policy field. They read
  committed local state, recheck the grant per call and never write. `POLICY_JSON` is now
  either the legacy array or the `portfolio-read-policy-v2` object (D115, D116). Whether
  each counts as a published read contract for #1707 acceptance 2 is a slice 0 check.
  `mcp-serve` (stdio MCP over the agent queries) also exists.

The card assumed an approved workbench-v2 bundle "and its loopback server". Both are now
shipped source, but neither is a data contract Wheelhouse can read: one is HTML, the other
serves HTML.

## Relation to portfolio-workbench

Drift comes from two places computing or deciding what is shown. Rule: **PI's query layer
is the only source of truth; the tab renders its answers and computes nothing.** No
ranking, no dormancy threshold, no similarity logic in Wheelhouse. PI's own page already
follows this ("nothing is ranked or decided in the page"), so the tab inherits its
contract rather than re-deriving it.

| | A. Run the read CLI queries, draw natively (decided) | B. Read the v2 bundle as standalone JSON (possible later) | C. Embed the generated HTML page | D. Embed `workbench-serve` |
| --- | --- | --- | --- | --- |
| Truth | Same queries the bundle is built from | The workbench's own bundle | The workbench | The workbench |
| PI change needed | None | A standalone JSON command, which needs its own contract and approval in PI | None | None, but it serves HTML only |
| New in Wheelhouse | A subprocess adapter and a draw pass | The same adapter, one call | A web view and a file path | A web view, a supervised server, and handling its stderr token (PI tells operators not to capture it) |
| Freshness | Current with PI's registry, grant rechecked per call | Snapshot, stale until regenerated | Snapshot | Rebuilt per page load |
| Drift risk | Two renderers of one contract; summary plus evidence only | Lowest | None in content | None in content |

**Decided (Nano, 2026-12-07, DECISIONS.md pi-tab-source): A for the first slices, written
against a `PortfolioSource` port so B replaces the adapter if PI ever approves a standalone
JSON contract for the bundle.** An embedded v2 bundle is not that contract. C needs a web
view for a page that is stale by design. D needs a web view and a token handoff PI advises
against.

## Data it reads

All through `portfolio-cli`, as `agent-query` v2 (response `schema_version` 2; any other
version fails closed, PI D21) and `registry-query` for the entity list:

| Section | Query | Notes |
| --- | --- | --- |
| Inventory | `registry-query entities` (Project, Repository) | Paged, `limit` 1 to 100 |
| Context | `get_project_context{project}` | Lifecycle, maturity, activity, ownership claims with basis, validity and evidence |
| Relationships | `explain_project_relationships{project}` | Typed, with applicability and selection |
| Similar | `find_similar_projects{project}` | Shared contract ids or exact labels; **no score** |
| Duplicates | `identify_duplicates`, `recommend_consolidation` | Candidates only |
| Capabilities | `find_existing_capability` | Who provides what |
| Priorities | `get_portfolio_priorities` | Claimed objectives only; empty until claims exist |
| Activity, dormancy | `get_activity_candidates{project?}` | Needs `CONFIG_JSON` and a `DERIVED_JSON` from PI's `derive`; read only |

Not in the first slices: what-if and the priority report (`priorities-report`), the
evidence store (`evidence-read`), knowledge and memory (`knowledge-read`, `memory-read`),
proposals and resume (`resume`). Each now has a PI command, but each needs its own policy
field or input file (`evidence_scopes`, `knowledge_scopes`, `handoff_repositories`, a saved
priorities input) and its own slice 0 contract check. Add them one at a time after slice 4.

### Evidence and wording come from PI

PI already marks what must not be overstated; the view model keeps those marks and refuses
to render around them:

- Duplicate and consolidation rows carry `verified_duplicate: false` and `decision_required:
  true`. The tab says "candidate", never "duplicate". Similar projects show no score.
- Dormancy is "observed inactivity for the window, not abandonment" (PI D10). The tab shows
  "no activity since <date>" and the window. `unknown` and `metadata` are never shown dormant.
- Activity items carry `basis` (`observed` or `inferred`), `advisory: true` and
  `snapshot_complete`. Observed, inferred, planned and approved look different, with a text
  label as well as colour (PI's provenance rule).
- An item without evidence, or without `advisory`/`decision_required` where PI sets them, is
  not shown as an insight. It is counted in a visible "n hidden: incomplete" line (PT5).
- Claims `possibly_superseded` are labelled, never shown as settled.

## Grant and scope

PI's access model is part of the contract. The tab must respect it:

- `POLICY_JSON` is an operator-maintained local read policy. Wheelhouse takes its **path**
  from config and never generates, edits or widens it. Wheelhouse holds no GitHub token;
  `derive` and the binding check are token-free by PI's design (D93).
- A hidden, denied or missing project gives the same empty `missing_or_unavailable` answer.
  The tab shows it as "not available in this view", never as an error and never as a count.
- Config (new `[portfolio]` keys, validated at load): `cli` (path to `portfolio-cli`),
  `database`, `registry_id`, `policy`, and optional `sync_config` and `derived`. Paths
  only. Unset means the tab shows a setup state naming the missing key (PT6).
- The data held in the tab is as sensitive as PI's most sensitive source (UI-PROPOSAL
  option A). It stays in memory, is never written to disk or logs, and is dropped when the
  tab closes. The tab header shows the knowledge and effective times, so the access scope is
  visible on every view. Slice 0: no CLI query reports the grant size (only the workbench
  bundle does), so the tab says "scope not reported" and never counts the policy's sources
  itself. Showing it needs a PI-side change, PI's call.

## Shape: port plus pure view model

Mirror the LEL tab, already a pure state machine (`gui/lel_tab.rs`): it returns the call
the shell must make (there `rusty_mill_board --call`), never reads the source itself, and
takes the reply back. Here the call is a `portfolio-cli` invocation.

- `PortfolioSource` (port): one method per section, each `Result<Page, SourceError>`.
  Adapter 1 runs `portfolio-cli` with a fixed argument vector (no shell, no string
  interpolation), a timeout and an output size cap. Adapter 2 is a test fake. The bundle
  adapter (B) is added when PI offers JSON, which is the second real caller.
- `View` (pure, no I/O): `Unconfigured | Loading | Empty | Failed(reason) | Ready { scope,
  lists, partial, truncated }`. A stale `Ready` always carries its `as_of`; `Failed` keeps
  the last good snapshot only as a labelled, dimmed one.
- Exit 2 is `Ready` with `partial: true` and a Partial banner, not a failure. Only
  `agent-query` exits 2: `registry-query` exits 0 or 1 and its reply has no `partial`
  (slice 0). An empty read that is partial or truncated is `Ready`, never `Empty`. Exit 1 is
  `Failed` with PI's stderr line shown as text (no markup). A derived-file binding mismatch
  ("run development and derive again") is shown as that instruction.
- Cursors are PI's opaque tokens, copied unchanged. A changed registry invalidates them:
  the tab restarts the list from the top. PI's `snapshot` hash tells the tab when nothing
  changed, so an unchanged answer does not redraw.

## Refresh

- **No N+1.** The workbench builds all views for every project, which is many calls. The tab
  loads the cheap lists first (entities, duplicates, consolidation, capabilities, activity
  candidates) and fetches one project's context, relationships, similar and next actions
  only when it is selected.
- Fetch on first show and on an explicit refresh key. Re-fetch on show if older than a stale
  window (default 5 minutes). No timer polling in the first slice (PT3).
- Each call reads PI's committed registry, so "live" means current with PI's last sync or
  publish. The tab never triggers a PI sync, which spends GitHub calls and is PI's job (PT4).
  It shows PI's own `knowledge`, `effective` and `stale_before`, amber past the window.
- One call in flight per list; a reply that does not match is dropped (LEL's D173 rule).
- A failure keeps the previous snapshot visible, marked stale, with the error line.

## Seam needed from #1705

DECISIONS.md tab-seam settles a small trait: draw, input, optional badge chip. This tab is
its second caller after LEL, so it tests whether that shape is enough. Beyond the settled
three it needs:

1. **A way to ask the shell to make a call and receive the reply** (LEL's `Call` and
   `loaded` pattern). If #1705 keeps that LEL-specific, the trait needs a generic form.
2. **A redraw handle**, so a reply that lands off-thread repaints an idle window.
3. **A shown/hidden hook**, so stale data refreshes on show instead of on a timer.
4. A stable tab id and title for the tab strip.

Items 1 to 3 widen the settled shape. Proposal: #1705 ships the trait with LEL's real needs
only; this tab adds whatever LEL did not need in its own first code PR and asks #1705 to
add nothing speculatively (PT2). `rusty-term-expert` is consulted before the trait is touched.

## Read-only scope

Nothing in the tab writes: no sync, no derive, no dismiss, no mark, no handoff or proposal,
no export, no open-PR. No key is bound to an action; advisory items show who decides and
carry no button, as in PI's page. A row may show a copyable repository identifier. Acting on
a recommendation stays in PI or the board. The paused city view is out of scope.

## Slice plan

| Slice | What | Gate |
| --- | --- | --- |
| 0 | Re-check the contracts with `portfolio-intelligence-expert` and confirm that a Wheelhouse subprocess call to `portfolio-cli` counts as a published read contract or CLI (acceptance 2). Link #1014. | Expert confirms |
| 1 | `View` model and `PortfolioSource` fake, with tests: happy, empty, error, partial (exit 2), stale, unconfigured, wrong schema version, hidden item, missing evidence, fixed wording. First code slice (acceptance 4). | Nano lifts the #1707 implementation hold |
| 2 | CLI adapter: fixed argv, timeout, size cap; parse failures surface as `Failed`. Fixture outputs copied from PI's `contracts/v2/examples`. | After 1 |
| 3 | Draw pass and tab registration through the #1705 seam; `[portfolio]` config. Merged: #2312 (host), #2314 (multi-tab hosting), #2316 (registration). Pixel-drawn (Nano, 2026-12-07). | After #1705 merges |
| 3b | Refresh key: `TabKey::Refresh` on plain R (D1089, D1059). PR #2344. | After 3 |
| 4 | Activity and dormancy list (needs `sync_config` and `derived`), per-project detail. Merged: #2319 (findings grouped by kind), #2325 (`TabKey::Enter`), #2322 (select, Enter opens detail). No dormancy chip for now: `badge()` stays `None` (Q1007, open, non-blocking; the expert recommends none, since a chip means "what waits" and dormancy is observed inactivity, not abandonment). | After 3 |
| 5 | Further PI views one reader at a time (resume, evidence, what-if, knowledge, proposals). A bundle adapter (B) only if PI approves a standalone JSON contract. | Slice 0 check per reader; PI approves its side |

One card, one PR; docs and code never share a PR.

## Slice 0 findings (2026-12-08, PI `51a2f4d`)

Confirmed: `agent-query` v2 and `registry-query` are published, versioned read contracts
(AGENT-QUERY.md, QUERIES.md; PI D21, D115, D116), so a subprocess call counts for acceptance 2.
Corrections to this note's first draft:

1. `registry-query` never exits 2 and has no `partial` field; only `agent-query` does.
2. The grant size is in the workbench bundle only, not in either query.
3. PI's `WORKBENCH.md` still says `workbench-serve` has no token, against PI D134/D135. It
   does not affect approach A.
4. Activity items cite `evidence` as entity ids, not records. `decision_required` is on
   `recommend_consolidation` and activity items, not on `identify_duplicates`; the adapter sets
   `Finding::hedged` from whichever hedge the item carries (`verified_duplicate: false`,
   `advisory`, `decision_required`).
5. `get_activity_candidates` needs the derived document; `mcp-serve` does not take one.

Slice 1 landed as `wheelhouse::portfolio` (#2215).

## Out of scope

Changes to PI's contracts or repository (a JSON bundle command, if wanted, is a card in PI),
acting on recommendations, any Wheelhouse-side scoring, persistence beyond memory, the city
view, an embedded web view, and a second portfolio UI.

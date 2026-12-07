# Wheelhouse: Portfolio Intelligence tab (design note, #1707)

Design only. No code starts until Nano approves this plan (card #1707 acceptance 5).
Questions with recommended defaults: [QUESTIONS.md](QUESTIONS.md), section "Portfolio Intelligence tab".

## What the tab is

A read-only Wheelhouse tab showing what Portfolio Intelligence (PI) already derives:
repository inventory, activity, dormancy and consolidation candidates, each with its
evidence. PI keeps discovery, analysis and recommendations, and its store. Wheelhouse owns
no data (charter), reads through PI's existing client or API only (DECISIONS.md
read-via-clients), and acts on nothing.

**Not verified here.** PI lives in its own repository, outside this session's reach. Every
statement about its contracts below is an assumption for `portfolio-intelligence-expert` to
confirm (slice 0). Acceptance 2 forbids assuming a new contract.

## Relation to portfolio-workbench-v2

The risk is a second, drifting portfolio UI. Drift comes from two places computing or
deciding what is shown. So the rule is: **PI output is the only source of truth; the tab
renders it and computes nothing.** No scoring, ranking, dormancy threshold or similarity
logic in Wheelhouse. Given that, two shapes remain:

| | A. Native tab (recommended) | B. Embed workbench-v2 and its loopback server |
| --- | --- | --- |
| Truth | PI read contracts, same as the workbench | Same, through the workbench |
| UI stack | The existing `gui` draw path; no new dependency | Needs a web view in the GUI; a large new dependency and process |
| Lifecycle | One pure state machine, as the LEL tab | Wheelhouse must start, supervise and secure a server |
| Drift risk | Two renderers of one contract; kept small by showing a summary and the evidence, not the workbench's full browsing | None in content; a second UI stays in the workbench |
| Cost | A view model and a draw pass | Smallest code, largest runtime |

Recommendation: A, scoped to summary plus evidence, with the workbench remaining the place
for deep exploration. This is a trade-off Nano decides (Q8); it is not obvious.

## Data it reads

Four lists, all read through PI's CLI or its published read contract (assumed names, to
confirm): repositories (identity, default branch, last sync), activity (last push or
commit date per repository), dormancy (repositories past PI's own threshold) and
overlap/consolidation candidates (pairs or groups with the basis for the match).

Every insight row carries its evidence, or it is not shown as an insight:

- Evidence is PI's own: dates, commit or manifest references, matched headings. The tab
  shows what PI returns and synthesises none.
- Dormancy reads "no activity since <date>", never "abandoned".
- Overlap reads "similar to <repo> on <basis>", never "duplicate". Wording is fixed in the
  view model so a renderer cannot upgrade it.
- A row with no evidence is dropped from the insight lists and counted in a visible "n
  hidden: no evidence" line, so the gap is seen rather than silent (Q12).

## Shape: port plus pure view model

Mirror the LEL tab, already a pure state machine (`gui/lel_tab.rs`): it returns the call the
shell must make, never reads the source itself, and takes the reply back.

- `PortfolioSource` (port): `fetch() -> Result<Snapshot, SourceError>`. Adapter 1 shells out
  to PI's CLI with a fixed argument list and a timeout; adapter 2 is a test fake. A
  loopback-API adapter is added only if the CLI cannot serve a field (no abstraction before
  a second real caller).
- `View` (pure, no I/O): `Loading | Empty | Failed(reason) | Ready { as_of, stale, lists }`.
  Illegal states are unrepresentable: a stale `Ready` cannot lose its `as_of`, and `Failed`
  keeps the last good snapshot only as a labelled, dimmed one.
- Wheelhouse reads PI's output as PI emits it. It never parses PI's store files.

## Refresh

- Fetch on first show and on an explicit refresh key. Re-fetch on show if older than a
  stale window (default 5 minutes). No timer polling in the first slice (Q10).
- Refresh reads PI's current output. It never triggers a PI sync, because a sync spends
  GitHub calls and is PI's job (Q13). If PI is behind, the tab shows "as of <PI's sync
  time>", amber past the stale window.
- One call in flight; a reply that does not match is dropped (same rule as LEL, D173).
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

Items 1 to 3 widen the settled shape. Proposal: #1705 ships the trait with LEL's real
needs only; this tab adds whatever LEL did not need in its own first code PR and does not
ask #1705 to add anything speculatively (Q11). `rusty-term-expert` is consulted before the
trait is touched.

## Read-only scope

Nothing in the tab writes: no sync trigger, no dismiss, no mark, no export, no open-PR. No
key is bound to an action. A row can show a copyable repository identifier and, if the
workbench has a stable URL scheme, a link to it (Q9). Acting on a recommendation stays in
PI or the board. The paused city view is out of scope.

## Slice plan

| Slice | What | Gate |
| --- | --- | --- |
| 0 | Confirm PI's read contract and CLI with `portfolio-intelligence-expert`; link roadmap card #1014. Fixes the field list. | Contract confirmed in PI |
| 1 | `View` model and `PortfolioSource` fake, with tests: happy, empty, error, stale, missing evidence, fixed wording. First code slice (acceptance 4). | Nano approves this plan |
| 2 | CLI adapter with fixed args, timeout and size cap; parse errors surface as `Failed`. | After 1 |
| 3 | Draw pass and tab registration through the #1705 seam; refresh key. | After #1705 merges |
| 4 | Evidence drill-down for one row; header chip with the dormancy count (badge); optional slow poll. | After 3 |

One card, one PR; docs and code never share a PR.

## Out of scope

Changes to PI's contracts or repository, acting on recommendations, any Wheelhouse-side
scoring, and persistence (the last snapshot lives in memory only), the city view, and a
second portfolio UI.

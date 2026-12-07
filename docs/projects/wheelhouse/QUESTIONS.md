# Wheelhouse: open questions for Nano

Each question has a recommended default. An answered question moves to
[DECISIONS.md](DECISIONS.md) with the date and where he said it, and its row is removed
here. Nothing below has been acted on.

No question is open. Q1 to Q7 were answered on 2026-12-07; see DECISIONS.md names,
no-alias, config-fallback, tab-seam, board-owns-code, no-expert-yet and read-via-clients.
Answering them does not start #1704: that still needs Nano's explicit go.

## Portfolio Intelligence tab (#1707)

Design: [PORTFOLIO-TAB.md](PORTFOLIO-TAB.md). Nothing below has been acted on.

| # | Question | Recommendation |
| --- | --- | --- |
| PT1 | How does the tab get Portfolio Intelligence's data: run its `agent-query` and `registry-query` through `portfolio-cli` and draw natively, wait for a JSON workbench-v2 bundle, or embed the HTML page? Neither a server nor a JSON bundle exists today. | Run the CLI queries now, behind a port, and swap in the bundle when PI offers it. No web view. |
| PT2 | Who adds the call/reply path, redraw handle and shown/hidden hook to the tab trait? | This tab's first code PR, for whatever LEL did not need. #1705 stays minimal. |
| PT3 | Refresh on show (stale after 5 minutes) and on key only, or also a slow poll? | On show and on key. No poll in slice 1; revisit after use. |
| PT4 | May a refresh ever trigger a Portfolio Intelligence sync or derive? | No. They spend GitHub calls and belong to PI. |
| PT5 | Items missing evidence or PI's advisory flags: hide with a count, or show flagged? | Hide with a visible "n hidden: incomplete" count, so nothing reads as an insight without evidence. |
| PT6 | Where does the tab's config live and who owns the grant policy? | `[portfolio]` keys in Wheelhouse config (CLI path, database, registry id, policy path, optional sync config and derived file). The operator keeps the policy; Wheelhouse never writes or widens it. |
| PT7 | Ask the Portfolio Intelligence project for a JSON-emitting bundle command (its card, its approval)? | Yes, after slice 1 shows what the tab needs. Not before. |

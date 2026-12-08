# Open questions: Wheelhouse

Generated from remind-me on 2026-12-07 by `rusty-remind-me export --template questions --project Wheelhouse`; do not hand-edit.
Q1001 and up are global; lower numbers are this project's legacy numbers.

- [ ] Q-MB1 (2026-12-07, n): How fresh should the visible Mill Board tab keep itself? — recommend: Poll `board_events` every 20 s while visible; Refresh key always; nothing while hidden. Cheap change check; matches "see the board where agents run" without load. Manual only is simpler but goes stale.
- [ ] Q-MB2 (2026-12-07, n): One `[board]` config section (`url`, `client`) shared by both tabs, with `[lel]` as fallback? — recommend: Yes. Two tabs, one board. Extends config-fallback.
- [ ] Q-MB3 (2026-12-07, n): Which cards count as "needs Nano" on the Mill Board tab? — recommend: The board's tags `needs-nano` and `gate:owner`, as the board reports them. The tab adds no rule of its own; Mill Board keeps authority.
- [ ] Q-MB4 (2026-12-07, n): Draw visual frames for the Mill Board tab before slice S2? — recommend: Yes, one short frame set by the design expert on Nano's machine; skip if S2 is built as a plain list first. Cloud sessions cannot edit Paper. Recommend plain list first, then frames.
- [ ] PT2 (2026-12-07, n): Portfolio Intelligence tab: who adds the call/reply path, redraw handle and shown/hidden hook to the tab trait? — recommend: This tab's first code PR, for whatever LEL did not need. #1705 stays minimal.
- [ ] PT3 (2026-12-07, n): Portfolio Intelligence tab: refresh on show (stale after 5 minutes) and on key only, or also a slow poll? — recommend: On show and on key. No poll in slice 1; revisit after use.
- [ ] PT4 (2026-12-07, n): Portfolio Intelligence tab: may a refresh ever trigger a Portfolio Intelligence sync or derive? — recommend: No. They spend GitHub calls and belong to PI.
- [ ] PT5 (2026-12-07, n): Portfolio Intelligence tab: items missing evidence or PI's advisory flags: hide with a count, or show flagged? — recommend: Hide with a visible "n hidden: incomplete" count, so nothing reads as an insight without evidence.
- [ ] PT6 (2026-12-07, n): Portfolio Intelligence tab: where does the tab's config live and who owns the grant policy? — recommend: `[portfolio]` keys in Wheelhouse config (CLI path, database, registry id, policy path, optional sync config and derived file). The operator keeps the policy; Wheelhouse never writes or widens it.
- [ ] PT7 (2026-12-07, n): Portfolio Intelligence tab: ask the Portfolio Intelligence project for a JSON-emitting bundle command (its card, its approval)? — recommend: Yes, after slice 1 shows what the tab needs. Not before.
<!-- remind-me sha256:4cccfa21d77ea6fd2c52f2300e8262c277faef0d6c586c69571b16374bb0c45e; verify: sed '$d' FILE | sha256sum -->

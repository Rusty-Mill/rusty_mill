
## Portfolio Intelligence tab (#1707)

Design: [PORTFOLIO-TAB.md](PORTFOLIO-TAB.md). Nothing below has been acted on.

| # | Question | Recommendation |
| --- | --- | --- |
| Q8 | Draw the tab natively from PI's read contract, or embed portfolio-workbench-v2 and its loopback server? | Native, summary plus evidence; the workbench stays the deep view. Embedding needs a web view and a supervised server. |
| Q9 | Show a link to open the workbench from a row? | Yes if the workbench has a stable URL scheme; copy-only otherwise. A link is not an action on PI. |
| Q10 | Refresh: on show and on key only, or also a slow poll? | On show (stale after 5 minutes) and on key. No poll in slice 1; revisit after use. |
| Q11 | Who adds the redraw handle and shown/hidden hook to the tab trait? | This tab's first code PR, if LEL does not need them. #1705 stays minimal. |
| Q12 | Rows with no evidence: hide with a count, or show flagged? | Hide with a visible "n hidden" count, so nothing reads as an insight without evidence. |
| Q13 | May a refresh ever trigger a PI sync? | No. Sync spends GitHub calls and belongs to PI. |

# Wheelhouse: decisions

Only what Nano has stated. Each row gives the date, the reason, and where he said it
(a remind-me id). Recommendations not yet answered stay in [QUESTIONS.md](QUESTIONS.md).
Agents do not add defaults here. The first five were stated by voice on 2026-12-06; the last seven answer QUESTIONS.md Q1 to Q7 and were stated by Nano on 2026-12-07.

| Key | Decision | Why | Date | Source |
| --- | --- | --- | --- | --- |
| name | The app is named Wheelhouse and is discussed separately from Rusty Term. Mill Floor was the runner-up. | Rusty Term is the terminal; the surrounding app needs its own name. | 2026-12-06 | `mem_68144f4d67234556b9cbeac1f2f9176e` |
| promote-mux-gui | Promote `rusty-mux-gui`; do not build a second shell. | The mux GUI binary already is the app; a second shell would duplicate it. | 2026-12-06 | `mem_a89d583de52f40d0b4c69632d3ddb989` |
| move-lel-tab | Move the Let Em Loose tab code out of the `rusty_term` library into Wheelhouse. | Keeps the terminal library single-purpose. Authorises nothing by itself: #1705 is owner-gated. | 2026-12-06 | `mem_a89d583de52f40d0b4c69632d3ddb989` |
| stay-in-repo | Stay inside `rusty_mill` for now. | Wheelhouse links `rusty_term` and the mux client crates directly. | 2026-12-06 | `mem_6da0e2a44f134c138449eb0917552aff` |
| further-tabs | Mill Board and Portfolio Intelligence views follow as further tabs. | Same window, one app. | 2026-12-06 | `mem_a89d583de52f40d0b4c69632d3ddb989` |
| names | Bin `wheelhouse`, crate `wheelhouse`, moved to `crates/apps/wheelhouse`. Authorises nothing by itself: #1704 is owner-gated. Answers Q1. | The cleanest names; accepted the recommended default. "1. Agree". | 2026-12-07 | Wheelhouse decision record |
| no-alias | No `rusty-mux-gui` alias. The rename cuts over at once, and `rusty_term --gui` and mux autostart change in the same PR. Answers Q2. | `publish = false`; the only users are inside this workspace. "2. Cut over at once". | 2026-12-07 | Wheelhouse decision record |
| config-fallback | Read the old config locations and `[lel]` keys as fallbacks for one release, warn once, write only the new ones. Answers Q3. | Existing configs keep working through the rename and the tab move. "3. Agree". | 2026-12-07 | Wheelhouse decision record |
| tab-seam | `rusty_term::gui` exposes a small tab trait (draw, input, optional badge chip), added only when #1705 has the Let Em Loose tab as its first real caller. Answers Q4. | No abstraction before a real call site. "5. Concur". | 2026-12-07 | Wheelhouse decision record |
| board-owns-code | The Mill Board project `wheelhouse` takes ownership of the code paths once #1704 lands. Until then it owns `docs/projects/wheelhouse` only. Answers Q5. | Cards for the new crate route to the right project. "4. Yes". | 2026-12-07 | Wheelhouse decision record |
| no-expert-yet | No Wheelhouse expert or pack yet. Ask `rusty-term-expert` about moved code; revisit when #1706 starts. Answers Q6. | The docs are small; an expert is premature. "6. Concur". | 2026-12-07 | Wheelhouse decision record |
| read-via-clients | The Mill Board and Portfolio Intelligence tabs read through each system's existing client or API, never its store; each design note confirms it. Answers Q7. | Wheelhouse owns no data and never writes around the owning system. "7. Concur". | 2026-12-07 | Wheelhouse decision record |
| pi-tab-source | The Portfolio Intelligence tab runs Portfolio Intelligence's existing read-only `portfolio-cli` queries behind a source port and draws natively. A standalone JSON bundle adapter would replace the CLI adapter only if Portfolio Intelligence approves such a contract; the embedded v2 bundle is not one. No web view, no server. Answers PT1. Authorises nothing by itself. | Same source of truth as the workbench, no new Wheelhouse dependency, and nothing needed from Portfolio Intelligence now. "Concur". | 2026-12-07 | Reported: Nano's reply "Concur" relayed in the project thread; no remind-me id yet |
| pi-tab-plan | Reported: Nano replied "Approved" in the project thread to the plan in [PORTFOLIO-TAB.md](PORTFOLIO-TAB.md). **Code stays gated:** the #1707 implementation hold remains until Nano lifts it explicitly; no code PR, server launch or live data. Slice 0 (re-check contracts with `portfolio-intelligence-expert`) comes first, then slice 1 as its own PR; slices 3 onward also wait for #1705. Authorises no merge and no change in Portfolio Intelligence. | Card #1707 acceptance 5 requires the owner's approval of the plan before any code PR. | 2026-12-07 | Reported: the thread message, no remind-me id yet; a direct source is added when one exists |

The board setup (project `wheelhouse`, cards #1703 to #1707, all but #1703 `gate:owner`) is
recorded in `mem_8ec43ce894964f4cab49d912e4129600`, `mem_34520fa8d016499ab1e269266d96b5d3`
and `mem_ec229b19da0b47d896f3f0ab2eabf336`.

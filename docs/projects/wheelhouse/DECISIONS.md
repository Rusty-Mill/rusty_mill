# Wheelhouse: decisions

Only what Nano has stated. Each row gives the date, the reason, and where he said it
(a remind-me id). Recommendations not yet answered stay in [QUESTIONS.md](QUESTIONS.md).
Agents do not add defaults here. All five were stated by voice on 2026-12-06.

| Key | Decision | Why | Date | Source |
| --- | --- | --- | --- | --- |
| name | The app is named Wheelhouse and is discussed separately from Rusty Term. Mill Floor was the runner-up. | Rusty Term is the terminal; the surrounding app needs its own name. | 2026-12-06 | `mem_68144f4d67234556b9cbeac1f2f9176e` |
| promote-mux-gui | Promote `rusty-mux-gui`; do not build a second shell. | The mux GUI binary already is the app; a second shell would duplicate it. | 2026-12-06 | `mem_a89d583de52f40d0b4c69632d3ddb989` |
| move-lel-tab | Move the Let Em Loose tab code out of the `rusty_term` library into Wheelhouse. | Keeps the terminal library single-purpose. Authorises nothing by itself: #1705 is owner-gated. | 2026-12-06 | `mem_a89d583de52f40d0b4c69632d3ddb989` |
| stay-in-repo | Stay inside `rusty_mill` for now. | Wheelhouse links `rusty_term` and the mux client crates directly. | 2026-12-06 | `mem_6da0e2a44f134c138449eb0917552aff` |
| further-tabs | Mill Board and Portfolio Intelligence views follow as further tabs. | Same window, one app. | 2026-12-06 | `mem_a89d583de52f40d0b4c69632d3ddb989` |

The board setup (project `wheelhouse`, cards #1703 to #1707, all but #1703 `gate:owner`) is
recorded in `mem_8ec43ce894964f4cab49d912e4129600`, `mem_34520fa8d016499ab1e269266d96b5d3`
and `mem_ec229b19da0b47d896f3f0ab2eabf336`.

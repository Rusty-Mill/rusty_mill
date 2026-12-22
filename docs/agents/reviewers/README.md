# Expert reviewers

Read-only PR reviewers synced from [Rusty-Mill/Expert-Agents](https://github.com/Rusty-Mill/Expert-Agents).
They are not design experts and are not in the CLAUDE.md "Project experts" table.

| Reviewer | Claude subagent | Codex prompt |
|---|---|---|
| bbp-swf | `.claude/agents/bbp-swf-expert.md` | `bbp-swf-expert-codex.md` |
| mill-board | `.claude/agents/mill-board-expert.md` | `mill-board-expert-codex.md` |
| rocket-league | `.claude/agents/rocket-league-expert.md` | `rocket-league-expert-codex.md` |

Invoke with `subagent_type: "<name>-expert"` on a PR head SHA, or give the Codex file to
`codex exec`. Every Bash call runs `.claude/hooks/expert-readonly-guard.py`, which blocks writes.

A reviewer never replaces CI, D4, owner confirmation or the merge queue. Its findings are
advice; scores and caveats are in the Expert-Agents `reports/SCOREBOARD.md`.

Files here are copies. Never edit them: change Expert-Agents, bench the change, then re-sync
(`python3 -m sync <expert> --target <checkout>`; `--check` shows drift).

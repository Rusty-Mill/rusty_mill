# Expert reviewers

Read-only PR reviewers synced from [Rusty-Mill/Expert-Agents](https://github.com/Rusty-Mill/Expert-Agents).
They are not design experts and are not in the CLAUDE.md "Project experts" table.

| Reviewer | Claude subagent | Codex prompt |
|---|---|---|
| bbp-swf | `.claude/agents/bbp-swf-expert.md` | `bbp-swf-expert-codex.md` |
| conhost | `.claude/agents/conhost-expert.md` | `conhost-expert-codex.md` |
| mill-board | `.claude/agents/mill-board-expert.md` | `mill-board-expert-codex.md` |
| mux | `.claude/agents/mux-expert.md` | `mux-expert-codex.md` |
| rocket-league | `.claude/agents/rocket-league-expert.md` | `rocket-league-expert-codex.md` |
| rusty-tokio | `.claude/agents/rusty-tokio-expert.md` | `rusty-tokio-expert-codex.md` |

**Claude Code:** invoke with `subagent_type: "<name>-expert"` on a PR head SHA. Every Bash call
runs `.claude/hooks/expert-readonly-guard.py`, a deny-list for pushes and GitHub writes.

**Codex:** give the `docs/agents/reviewers/*-codex.md` file to `codex exec`. No hook runs on this
path. Run it read-only (read-only sandbox) with no GitHub write credentials.

The hook is a second layer, not a sandbox. The boundary that holds is that a reviewer gets no
GitHub write credentials.

A reviewer never replaces CI, D4, owner confirmation or the merge queue. Its findings are
advice; scores and caveats are in the Expert-Agents `reports/SCOREBOARD.md`.

Files here are copies. Never edit them: change Expert-Agents, bench the change, then re-sync
(`python3 -m sync <expert> --target <checkout>`; `--check` shows drift).

# Expert PR reviewers

Read-only domain reviewers, synced from [Expert-Agents](https://github.com/Rusty-Mill/Expert-Agents).
A copy here is never edited; a change goes back to Expert-Agents as a variant and is benched there.

| Reviewer | Claude subagent | Codex twin |
|---|---|---|
| conhost | `.claude/agents/conhost-expert.md` | `conhost-expert-codex.md` |
| mux | `.claude/agents/mux-expert.md` | `mux-expert-codex.md` |
| mill-board | `.claude/agents/mill-board-expert.md` | `mill-board-expert-codex.md` |
| rusty-tokio | `.claude/agents/rusty-tokio-expert.md` | `rusty-tokio-expert-codex.md` |
| rocket-league | `.claude/agents/rocket-league-expert.md` | `rocket-league-expert-codex.md` |
| bbp-swf | `.claude/agents/bbp-swf-expert.md` | `bbp-swf-expert-codex.md` |

Each runs `.claude/hooks/expert-readonly-guard.py` before every Bash call, so it cannot write.
They are PR reviewers, not design experts; they are not in CLAUDE.md's "Project experts" table.

## Invoke

- Claude: `subagent_type: "<name>-expert"` with the PR number and head SHA.
- Codex: `codex exec` with the matching file in this directory as the prompt, pinned to the head SHA.

## Limits

Every reviewer here is a caveated, author-run archive (recall 0.48 to 0.73, precision 0.95 to 1.00;
see each report in Expert-Agents `reports/`). Expect missed defects. They are additive: they never
replace CI, D4, owner confirmation or the merge queue.

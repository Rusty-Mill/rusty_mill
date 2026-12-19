# Ai Env Manager: answered questions and pack history (frozen)

Frozen on 2026-12-19 by Mill Board #1712, when [DECISIONS.md](DECISIONS.md) and
[OPEN_QUESTIONS.md](OPEN_QUESTIONS.md) became generated exports of the remind-me log
(project `ai-env-manager`). This file keeps, unedited, what the hand-written files held
and the exports do not: the answered legacy questions, a superseded decision, and notes
on decision rows. Do not add to this file. Open questions live in remind-me and are
listed in OPEN_QUESTIONS.md; how to record new ones is in [SPEC.md](SPEC.md)
§ Recording decisions and questions.

## Answered legacy questions

Moved unedited from `handoff/OPEN_QUESTIONS.md` on `main` (last hand-written version,
commit 00fc0b6). Their answers are decisions in the log, listed in DECISIONS.md under the
same legacy `ai-env-manager` numbers; Q17 is answered by D56
(`mem_313f117fdf2e4990bb6357c1a17b54c3`), whose `answers` field now records it.

- [x] Q1 → D14 (2026-11-12, y for M1): How does Ai Env Manager relate to `library/`, which already catalogs prompts, skills, mods, claude-md and agents-md entries from git sources in place? a) absorb it over time (reuse its kinds and `sources.json`; `build.py` keeps running until the Rust core renders the catalog), b) keep separate, c) replace now. — interim choice: a) for the model only (D10); `library/` untouched. Asked on a decision card, 2026-11-12.
- [x] Q2 → D16 (2026-11-12, y for cards/code): Priority tier in `docs/projects/millwright/PRIORITIES.md`? millwright-expert recommends Low (like `skill_pack`, `expert_agents`), or fold into `skill_pack`/`library/`. — interim choice: design pack only (D13).
- [x] Q3 → D30, D31 (2026-11-12, n): Desktop at all? Keep M4's Tauri shell, or stop at CLI plus MCP? — interim choice: CLI and MCP only; no desktop work planned.
- [x] Q4 → D29 (2026-11-12, n): Which tools ship first: all 32 catalog entries, or Claude Code, Codex, Cursor, Gemini CLI, verified, then more? — interim choice: the four.
- [x] Q7 → D18 (2026-11-12, n): Overlaps to settle before cards: `skill_pack` (a source, and its Eval-Kit hook in M3), `expert_agents` (agent prompts), rusty_mux C39 agent setup (`--agent claude|codex|opencode|pi`, remind-me `mem_32c27c18d10346ca8ff6de6df5044bd1`). — interim choice: treat all three as sources or neighbours, not replaced.
- [x] Q11 → D24 (2026-11-13, n): May M0 take the `toml` crate (third-party, ask-first per D12) for the tool catalog, or keep the hand-rolled minimal reader of D19? — interim choice: hand-rolled reader behind a trait (D19); catalog parser not in the first slice.
- [x] Q12 → D36 (2026-11-13, blocking for Mill Board cards and for M1 sources work only): Q7's overlap check is partial. D18 says `skill_pack` and `expert_agents` were not read, yet Q7 is ticked. Finish the check on those two repos, or does Nano accept a partial check? — answered by Nano (D36): the overlap is not a concern because those repos are meant to fold into Ai Env Manager; the block on cards and M1 sources work is lifted. Pointed to from D18's follow-up (Q10 stays).
- [x] Q13 → D35 (2026-11-14, n): GUI order and v1 scope, not answered by Nano: (a) GUI before the MCP server (D33), (b) v1 = list plus enable/disable with plan preview and confirm (D34). — interim choice: both as written, `[default]`.
- [x] Q14 → D37 (2026-11-14, n): Source conflict on GUI scope. remind-me `mem_3e1c2433807747f4a6a94a1fc9e72790` (Nano, 2026-11-14, stated) says the GUI must also let him modify and edit the cataloged files in-app, widening D34's v1 (list plus enable/disable). Nano's later "Both as written" (D35) confirms D34 as the v1 scope. Not necessarily contradictory if in-app editing is a post-v1 step, but nobody has said when. Which release gets in-app file editing, and does it need its own plan-and-confirm rule for files we don't own (D6, D8)? — answered by Nano (D37): in-app editing is in v1.
- [x] Q15 → D38 (2026-11-14, n, not blocking the plan; blocks the editor slices that depend on the answer): D37 puts in-app editing in v1 but does not say (a) which files, (b) what "edit" means. (a) Cataloged entries (skills, and later plugins, agents, mods, key md files such as CLAUDE.md/AGENTS.md), or only the skill files the catalog holds today? Does it include files of tools that are not ours, such as an enabled entry's source folder? (b) Text edits to existing files only, or also create, rename and delete files and new entries? — interim choice: text edits to existing files inside a catalog entry's own folder (the source and, for a marked copy, the copy), no create/rename/delete, per `editor-plan.md`.
- [x] Q16 → D48 (2026-11-17, blocking the GUI folder picker only): May the GUI add `tauri-plugin-dialog` (new third-party crate plus its JS package, D12 ask-first; D31 covered Tauri itself only)? — interim choice: build recursion and the backend command shape without it; no dependency added until Nano says yes.
- [x] Q17 → D56 (2026-12-07, n): LEL manifest spec open questions 4 and 6 (PR #2210): may `rusty_orch` depend on a shared `ai_env_manifest` crate under Ai Env Manager, and is there a manifest-path flag? — answered: the one edge `rusty_orch` -> `ai_env_manifest` and its named CI exception, by Nano's card tap (D56); the CLI shape `aienv manifest check [--factory DIR] [FILE]` with no flag or env var beyond `FILE` is a [default]. Not authority to implement or merge.

## Superseded decision

The export hides superseded decisions. ai-env-manager D13
(`mem_94e18c203fe441b0966d0759a2c3609d`) is superseded by D16
(`mem_a9f25b66798c4720be42e7e06b0e2e0a`); look it up with `remind_me_get` by id. The
hand-written row, unedited:

| # | Decision | Why | Rejected | Tag | Source |
|---|---|---|---|---|---|
| D13 | No Mill Board project, cards, crate scaffold or PRIORITIES.md row until Nano sets a tier. Not part of any Millwright milestone or phase | AGENTS.md entry-rule and backlog-commit; a request to establish the project is not a priority | carding now | [default] | `millwright-expert` answer, 2026-11-12, citing `docs/projects/millwright/DECISIONS.md` entry-rule, backlog-commit |

## Decision rows: notes the export does not carry

- **Header of the hand-written DECISIONS.md**, unedited (its rules now live in SPEC.md
  § Recording decisions and questions):

  > Append-only. Newest last. Never edit a row; add one that says `confirms D<n>` or
  > `supersedes D<n>`. Implementers may revise `[default]` rows through
  > `ai-env-manager-expert` (new row, with why). `[stated]` rows need Nano.

- **Header of the hand-written OPEN_QUESTIONS.md**, unedited:

  > Claude Code: append here instead of stopping when a question isn't blocking.
  > Format: `- [ ] Q<n> (<date>, blocking? y/n): <question> — interim choice: <what you did>`
  > Resolved items are checked and point to the D#/QA entry that answers them.

- **D56's Tag column** read "[stated] for the edge and its CI exception; [default] for
  the CLI shape". The log stores D56 with `tag: stated` and marks `[default]` in the
  decision text before the CLI shape; read the generated row that way.
- **D17's `[stated]` tag** is corrected by D21 (`mem_0dee902eb9d4457f85ba5ed9370bcf1f`)
  and D22, which the log keeps as separate rows with no supersede link, so the export
  lists D17 as a live row. Read D17 with D21 and D22.

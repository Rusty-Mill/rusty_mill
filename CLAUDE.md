@AGENTS.md

Follow the current CONTRIBUTING workflow in AGENTS.md. The super-board robot is active under
`docs/super-board/autonomy-policy.md`; `/super-review` is part of its lanes, not of the human workflow.

## Project experts
Before asking Nano any design, scope or behaviour question, ask the expert for the paths involved.
Never ask Nano first. Most specific row first; paths not listed have no expert yet.

| Paths | Expert |
|---|---|
| `crates/libs/ui/rusty_term/src/gui/**` and GUI visual design (`docs/projects/term/gui-design/**`) | `rusty-term-design-expert`. Needs the Paper MCP server, which runs locally on Nano's Windows machine; in a cloud session it answers from its pack only and can't edit designs. Code behaviour of the GUI goes to `rusty-term-expert`. |
| `crates/libs/ui/rusty_term/**`, `crates/libs/ui/rusty_conhost/**`, `crates/apps/rusty_mux/**`, `crates/platform/rustils/crates/platform-windows/**` (condrv), `docs/projects/rusty_term/**`, `docs/projects/term/**`, `docs/projects/mux/**` | `rusty-term-expert` |
| `crates/apps/rusty_bbp_host/**`, `crates/libs/protocol/rusty_bbp/**`, `crates/apps/rusty_orch/**`, `crates/foundation/rusty_crdt/**`, `docs/bbp/**`, `docs/projects/let-em-loose/**`, `crates/apps/rusty_mill_board/**` for #595 inbox work, and any Mill Board card tagged `let-em-loose` | `let-em-loose-expert`. It records Nano's answers only with a pointer that counts ("Nano's answers: record once, reuse" below; a remind-me id only points to one), and its open questions go to `docs/projects/let-em-loose/handoff/OPEN_QUESTIONS.md`. Every Let Em Loose design is written to `docs/projects/let-em-loose/` and committed in its first draft PR, never only to `/mnt/project-files/` or session scratch (Nano, 2026-11-04, D94). |
| `docs/projects/ai-env-manager/**`, `library/**` (design changes; adding an entry needs no expert), and `crates/apps/ai_env_manager/**` once it exists | `ai-env-manager-expert`. `library/` is Ai Env Manager's domain model and is absorbed over time (pack D14). |
| `crates/libs/storage/rusty_fuse/**`, `docs/projects/rusty_fuse/**`, and any Mill Board card tagged `rusty_fuse` | `rusty-fuse-expert`. Sovereign cross-platform userspace filesystem (FUSE, ProjFS, FSKit). The first real backend is undecided; the expert escalates it. |
| `docs/projects/millwright/**` and any Mill Board card tagged `millwright`, for programme questions only (phase, gate, sequencing, which milestone, what waits). A system's design still goes to its row above. | `millwright-expert` |

Call it with `subagent_type: "<expert>"`. **Fallback:** if that type isn't available (cloud sessions can
fail to load agents), read `.claude/agents/<expert>.md` fresh at call time and spawn a general-purpose
Agent whose prompt is the file's body (everything after the frontmatter) followed by the question. That
counts as the expert. Never answer without it, and never copy the file's text anywhere.
**Missing expert:** if `.claude/agents/<expert>.md` doesn't exist either, use the next row that matches
the paths. Until `rusty-term-design-expert.md` lands, GUI visual-design questions go to
`rusty-term-expert`, which escalates them to Nano rather than answering (its pack, D10).
- ANSWER: act on it; the source is cited. An answer settles what to build, not permission: review,
  merge and owner gates still apply.
- ESCALATE: ask Nano exactly that block: question, options, recommendation. Nothing more.
- When Nano answers, anyone may capture it in remind-me (`remind_me_add`, `memory_type: decision`,
  `decision_ref: "next"`; AGENTS.md "Decisions and questions") with his words and a pointer that counts ("Nano's answers: record once, reuse" below).
  Then pass it to the expert with his words, where he said them and the memory id, so the expert
  can verify and reuse that memory. Only the expert adds rows to a pack's DECISIONS.md, and only
  number-only index rows (citing the global number) while the pack is unswitched; for a generated
  pack, update the global log and regenerate instead (AGENTS.md "Decisions and questions").
- Non-blocking *default*? Take the expert's recommendation, keep going, and let the expert log the
  question (`question_ref: "next"`) and cite its Q-number in the pack. This never applies to an ESCALATE, or to anything that
  reverses a `[stated]`/`[agreed]` row: those wait for Nano. If his authorship can't be shown
  by a pointer that counts (below), leave the question open and continue only unrelated work.

### Nano's answers: record once, reuse
Source: Nano in the Claude app, 2026-12-16, messages `cmsg_01P5B1QvxEr6zLcGBuwxxdMy8YA9Y1DCAJ1dyTgor8DA6W`
and `cmsg_01P5B1QvxEr6zLcGBuwxxdMyK8EPrDpqioks8nHXzNfyYN`. Not yet in remind-me: the next session
with it logs the decision (AGENTS.md "Decisions and questions") and replaces this line with its
number. An answer he has given is recorded once and reused.

**Counts as his words** (keep the pointer with the record):
- a tap on a decision card in the Claude app: the tap record and his user id;
- a message he typed or said in the Claude app or claude.ai, read by its message id;
- his message that the server copied into a coordinator relay and marks as his;
- a Mill Board comment or approval made under his own human board identity.

**A pointer only, never proof on its own:** a comment or review under the shared `baileyrd`
GitHub login; an agent's summary, brief, card comment or memory; a relay that says he agreed
without his message attached. Follow it to one of the sources above; a GitHub comment counts
when one of them points to it.

**Before asking him:** search remind-me (`memory_type: decision`, the project, the topic). If
a decision carries a pointer that counts, open it, check the words match, and check for a later
decision, correction or hold on the same scope. Cite the one that governs, keep superseded
entries as history, and go on without asking. If you can't tell which one governs now, don't
treat the older record as current. Ask only when there is no record, the pointer can't be read or doesn't match, the
question changes scope, cost or the options he chose between, or he said to ask first. Ask
through the expert's escalation or a decision card. Never ask him to repeat an answer as a
GitHub comment.

**Record once:** log it (AGENTS.md "Decisions and questions") with `tag: stated`, his words,
and the pointer in `metadata.source`. Later sessions cite the number.

This settles what Nano said, not approval of code: review, merge and owner gates, the
ask-first list, and the head-bound approval check (`.claude/bin/super-board-approval.py`)
are unchanged.

## Memory: rusty-remind-me

Use RemindMe for relevant prior decisions and context when it is available through
configured connections. Cross-surface access depends on those connections and any
opt-in sync; this file does not enable sharing. Current repository instructions,
source and review/merge safeguards take precedence over memory. Note conflicting
or stale entries rather than treating them as authority.

### Search first

- Before work about Nano, this repository, a past decision or a named crate, PR or
  issue, search available RemindMe tools with the relevant project, crate or ID.
- If the tools are not visible, search for `remind_me` tools when tool discovery is
  available. If the connection or tools remain unavailable, continue unrelated
  work using repository evidence and report the missing context or unsaved checkpoint.

### Save relevant decisions and facts

- When a relevant durable fact or decision is learned, save a terse entry with
  `remind_me_add` if available and permitted by the user's instructions. Use one
  fact per entry; set category (`fact` or `preference`), `memory_type: decision`
  for decisions, tags (project, crate, PR/issue IDs), entities and
  `metadata.rationale` explaining why.
- Include relevant PR activity (opened, merged, blocked and why), subject to the
  same privacy and availability rules. Verify the saved result before reporting
  a checkpoint as recorded.

### Capture at the end

- For a substantive session, use `remind_me_auto_capture` when available and
  permitted, with a descriptive title, tags, available relevant dialogue and a
  terse summary of topics, decisions, facts, action items and PR activity.
- Honor explicit do-not-save requests. Exclude secrets, tokens, credentials and
  unrelated sensitive personal information from all memory writes. Do not rely
  on credential scrubbing to remove other sensitive details. Never reconstruct
  unavailable dialogue or submit a blanket full conversation.
- For any mutating memory call, including capture, verify the saved result. If
  a timeout or connection failure leaves the outcome uncertain, check for the
  saved entry before retrying. Retry once only when the write is known not to
  have succeeded and the failure has been addressed. If success cannot be
  determined, report the uncertainty and do not risk a duplicate write.
- If saving is unavailable, continue unrelated work and report the unsaved
  checkpoint without claiming it was captured.

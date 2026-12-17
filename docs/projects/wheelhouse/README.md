# Wheelhouse: charter

Wheelhouse is the app: the single window of Nano's agentic development environment. It
hosts the terminal and, as tabs, views onto the systems around it. It is not a new shell.
Today's mux GUI program (`rusty-mux-gui`, crate `rusty_mux_gui`) is promoted to become
Wheelhouse. Decisions: [DECISIONS.md](DECISIONS.md). Open questions: [QUESTIONS.md](QUESTIONS.md).
Promotion steps: [PROMOTION-PLAN.md](PROMOTION-PLAN.md).

Wheelhouse is also where a reusable **UI SDK** is grown: a widget layer with glass built in,
meant to rebuild the Nexus frontend and apps like it (Nano, 2026-12-16). The SDK is not
Wheelhouse code; it lives in `rusty_render` (D1156), and Wheelhouse is its first caller. The
app itself stays a single cockpit, not a toolkit (Nano, 2026-12-14). See [UI SDK](#ui-sdk).

## Boundaries

| System | Role | Wheelhouse's relation |
| --- | --- | --- |
| Rusty Term (`rusty_term`) | Terminal library only | Linked as a library. Holds no app, tab or board code. |
| Rusty Mux (`rusty_mux`) | Persistent session server | Wheelhouse links the client crates and attaches to the server. |
| Let Em Loose | Decision inbox and claims | Reads the live inbox feed. Never writes around it. |
| Mill Board | Cards and progress | Reads, read-only first. |
| Portfolio Intelligence | Portfolio data and insights | Reads, read-only. |

Wheelhouse owns no data. Each tab reads from the system beneath it and that system keeps
its own authority and store. Wheelhouse never writes around them: any action goes through
the owning system's own interface. Tab writes: [WRITE-ACTIONS.md](WRITE-ACTIONS.md) (#1798).

## Tabs

| Tab | Source | Status |
| --- | --- | --- |
| Terminal | `rusty_term` and the mux client crates, linked directly | Exists (today's `rusty-mux-gui`) |
| Let Em Loose | Decision inbox and count chip, live inbox feed | Exists inside `rusty_term`'s `gui` module (`lel*.rs`); moves in #1705 |
| Mill Board | Cards and progress | Design note: [MILL-BOARD-TAB.md](MILL-BOARD-TAB.md) (#1706), awaiting approval |
| Portfolio Intelligence | Data and insights | Design first (#1707) |
| Markdown editor | `rusty_vmd` DocStore | Design note: [MARKDOWN-EDITOR-TAB.md](MARKDOWN-EDITOR-TAB.md) (#1799), awaiting approval |

## UI SDK

| Layer | Where | Wheelhouse's relation |
| --- | --- | --- |
| UI SDK (view tree, focus, motion, glass, widgets) | `rusty_render`, with `rusty_render_wgpu` for blur | First caller. No new crate (D1156). |
| Workbench (commands, keybindings, layout, tabs, settings) | Its own crate above the SDK | First user; Nexus adopts it later (D1160). |
| Nexus frontend rebuild | `Rusty-Mill/rusty_nexus` | Acceptance target: the SDK must build and run outside `rusty_mill`. |

Design: [UI-SDK.md](UI-SDK.md). What Nexus needs from it: [NEXUS-FRONTEND-INVENTORY.md](NEXUS-FRONTEND-INVENTORY.md).
Work: SDK slice cards in Mill Board project `wheelhouse`, each gated as UI-SDK.md states.

## Where it lives

- Repo: `Rusty-Mill/rusty_mill` (monorepo). Extract to its own repo only for a concrete
  forcing function, such as its own release schedule.
- Docs: `docs/projects/wheelhouse/`.
- Work: Mill Board project `wheelhouse`, owning `docs/projects/wheelhouse` only. Code
  paths are deliberately not owned by the board project yet; they stay with their current
  owners until #1704 lands (DECISIONS.md board-owns-code).

## Rules

- One card, one PR. Docs and code never share a PR.
- #1704 to #1707 are owner-gated: none starts without Nano's go-ahead.
- Design questions on moved or neighbouring code go to that code's expert first
  (`rusty-term-expert`, `let-em-loose-expert`), per CLAUDE.md.

## Decisions and questions

DECISIONS.md and QUESTIONS.md are generated from remind-me (project Wheelhouse)
by the `export` command named in each file's header; do not hand-edit them. The
last line of each is a seal over the file's exact bytes, and CI fails when it
no longer matches (`.github/scripts/check_export_seals.sh`). DECISIONS.md holds
only what Nano has stated, each row with its date, reason and record; agents do
not add defaults there. New questions are added in remind-me and take the next
global number. Answered questions from before the switch are frozen in
[QUESTIONS-legacy.md](QUESTIONS-legacy.md).

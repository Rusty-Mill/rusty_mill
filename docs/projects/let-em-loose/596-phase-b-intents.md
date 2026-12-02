# #596 Phase B intents

Card #596 · approved by Nano with edits on 2026-11-02 (D38) · rebuilt 2026-11-30

> **Provenance.** Rebuilt from card #596's intents comment and its "approved with edits" comment
> (both 2026-11-02), and D38. Nano's edits are applied. The original file in project files was lost.

Each intent runs twice in a fresh empty repo, once per policy ([596-value-scheduling-design.md](596-value-scheduling-design.md) §4).
Each is a cut-down version of something Nano already has, so an oracle exists for the holdouts and
for Nano's blind rating.

## Selection rules

- **Small:** about one builder-day each, 300 to 1,500 lines of Rust.
- **Checkable from the intent alone:** every acceptance line can become a black-box test through
  the CLI or a library entry point. Acceptance lines describe behaviour, never method (D38).
- **Varied gap kinds:** together they produce a design fork, a parsing edge case, a rule question
  and a perf trade-off.
- **At most one taste domain per intent.**
- **Rust, std plus at most two crates** each; each dependency justified.

## Intent format (Factory)

```yaml
id: <slug>
goal: <one sentence>
interface: <CLI or library surface the holdouts call>
acceptance: [<observable behaviours>]
non_goals: [<explicitly out>]
taste_domains: [<domains that escalate as `choose`>]
oracle: <the existing project the holdouts and Nano rate against>
```

## 1. `dedup-lite`: duplicate-file finder

A benchmark, not the #600 experiment.

- **Goal:** report groups of byte-identical files under a directory tree.
- **Interface:** `dedup <root> [--min-size N] [--json]`. One group per block, paths sorted, groups
  sorted by size descending then by first path. `--json` prints `[{size, paths:[…]}]`.
- **Acceptance:**
  - does not follow symlinks;
  - empty files are excluded unless `--min-size 0`;
  - an unreadable file is reported on stderr and skipped; exit code stays 0;
  - a 4,000-file, 1.3 GB tree takes under 2 s: warm cache, median of 5 runs, on Nano's desktop,
    both arms on the same host.
- **Non-goals:** deletion, hardlinking, near-duplicate matching.
- **Taste:** none.
- **Oracle:** rusty_fclone and fclone-lite (they agree on 81 groups on the rustup toolchains tree,
  2026-10-31). Nano's golden set (fixture trees and expected groups) is part of the holdout.

## 2. `tick-lite`: task list CLI (from rusty_tick)

- **Goal:** a single-user task list kept in one JSON file.
- **Interface:** `tick add <title> [--due <unix-ms>] [--list L]`, `tick ls [--list L]
  [--due-before <unix-ms>]`, `tick done <id>`, `tick reopen <id>`. Store path from `--store` or
  `TICK_STORE`.
- **Acceptance:**
  - ids are stable UUIDs;
  - `ls` lists open tasks first, then by due time (undated last), then by creation time;
  - an unknown id exits 2 with a message;
  - two concurrent writers never corrupt the store and neither write is lost;
  - a corrupt store is refused and left untouched.
- **Non-goals:** sync, recurrence, a UI.
- **Taste:** `cli-output` (the table layout of `ls`).
- **Oracle:** rusty_tick's task semantics (UUID ids, Unix ms times, default list `Inbox`).

## 3. `vt-grid`: terminal escape parser (from rusty_term)

- **Goal:** apply a VT100/xterm byte stream to a fixed-size character grid.
- **Interface:** `Grid::new(cols, rows)`, `grid.feed(&[u8])`, `grid.text()`, `grid.cursor()`; CLI
  `vtgrid <cols> <rows> < bytes` prints the grid.
- **Acceptance:**
  - printable UTF-8, including a code point split across `feed` calls;
  - CR, LF, BS and TAB (8-column tabs);
  - CSI A, B, C, D, H, f, and `J`/`K` with parameters 0 to 2;
  - scroll at the bottom line, auto-wrap at the last column;
  - unknown sequences are consumed, never printed;
  - malformed input never panics (holdouts include fuzzed bytes).
- **Non-goals:** colours and attributes (parsed and dropped), alternate screen, mouse.
- **Taste:** none.
- **Oracle:** rusty_term's parser on the same streams, text grid only.

## 4. `gate-board`: kanban rules core (from Mill Board)

- **Goal:** a library that decides whether a card move is allowed.
- **Interface:** `Board::from_toml(cfg)`, `board.move_card(card, to, actor) -> Result<Event,
  Refusal>`; a CLI reads moves as JSON lines on stdin and writes events or refusals as JSON lines.
- **Acceptance:**
  - columns have kinds (`queue`, `work`, `done`) and allowed transitions, each needing a capability;
  - a `gate` transition needs `admin`;
  - leaving a `work` column needs the actor's claim on the card;
  - a refusal names the missing capability;
  - replaying the event log rebuilds the same board;
  - a bad config is refused naming the field.
- **Non-goals:** storage, HTTP, MCP.
- **Taste:** `api-shape` (naming of the refusal enum and event types).
- **Oracle:** Mill Board's column and capability rules (`board_columns`).

## 5. `frag-check`: change-fragment checker (from rusty_mill `changes/`)

- **Goal:** validate change fragments and render the two views.
- **Interface:** `frag check <dir>`, `frag notes <dir>`, `frag changelog <dir>`.
- **Acceptance:**
  - file name is `<YYYY-MM-DD>-<slug>.md`;
  - front matter has exactly `category` and `changelog`, one line each;
  - `category` is one of Added, Changed, Deprecated, Removed, Fixed, Security;
  - the body starts with `## <the file's date> - <title>`;
  - `check` lists every violation with file and line, exit 1 if any;
  - `notes` prints newest first; `changelog` groups by category in the order above.
- **Non-goals:** editing files, git integration.
- **Taste:** none.
- **Oracle:** `.github/scripts/changes.py`; its output on the real `changes/` is a golden set.

## Holdouts

- Written by the holdout lens from the intent text only, on a model neither arm's builders use.
- Committed to Factory with a digest before the first run, in a path no sandbox profile mounts.
- Nano spot-checks each suite once.
- `dedup-lite` and `frag-check` golden sets join the holdout unchanged; the other three use oracle
  runs only for Nano's blind rating.

## Spend (D38)

Planning ceilings: $200 in total, a $25 hard cap per run, and a pause to report if the first paired
intent costs more than $40. These authorize no billed provider use by themselves (D38, ADR-0021).

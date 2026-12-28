# rusty_term GUI design: answered questions (frozen)

Frozen on 2026-12-25 by Mill Board #1712, when the pack's questions moved to a generated
file, [OPEN_QUESTIONS.md](OPEN_QUESTIONS.md), an export of the remind-me log (project
`rusty_term`, questions whose ref starts with `gui-design`). This file keeps, unedited, the
answered questions that `OPEN_QUESTIONS.md` held on `main` (last hand-written version,
commit 5489dc2). Do not add to it. The open items are in the log and listed in the
generated file. Q1006, already a global question, is in the log too; a global ref has no
prefix, so it is listed in the rusty_term pack's generated OPEN_QUESTIONS.md. How to
record new ones is in [SPEC.md](SPEC.md) § Recording decisions and questions.

## Answered legacy questions

- [x] Q3 (2026-11-03, n): Should "Take over" on an agent block act at once, or ask for confirmation first? — interim choice: design both in F3 and let Nano pick. — ANSWERED 2026-11-05: ask to confirm [stated], see D44
- [x] Q4 (2026-11-03, n): Is a light theme needed? — interim choice: dark only. — ANSWERED 2026-11-03: yes, light theme wanted [stated], see D24, D25
- [x] Q5 (2026-11-03, n): Can OSC 7501 status carry free text ("Editing zoom.rs"), or only a state? — interim choice: free text, with a fallback to the state word. — ANSWERED 2026-11-06 from code: yes, the `msg` field (base64) beside `state`/`kind`/`app` (`rusty_mux_status`, `server/tests/inspect.rs`); state word fallback kept, see D48
- [x] Q7 (2026-11-04, n): Should window chrome use fixed pack tokens or follow the terminal theme? — interim choice: follow the theme (as today). — ANSWERED 2026-11-04: C, fixed tokens for surfaces and text, accent from the theme [stated], see D34
- [x] Q8 (2026-11-04, n): Under D34, do status colours (success, failure) in chrome stay pack verdigris/oxide, or come from the theme palette (2/1) like the accent? — interim choice: pack tokens (D7 meaning), recorded in D34. — ANSWERED 2026-11-04: fixed pack tokens, verdigris/oxide ("design pack green and red") [stated], see D36
- [x] Q79 (2026-11-16, n, security-adjacent): Who may call `terminal.list-dir` (any block-call client, or only clients that may take a lease, so read-only share watchers cannot browse the server's disk), and should paths be limited to the block's pwd tree? — interim choice (as built): only a client that holds the input lease, no path limit, 1000 entries (D80 b, handoff D303). — ANSWERED 2026-11-16T18:35:39Z: A (lease needed, any path as the server's account, no confinement to the block's folder tree) [stated], Nano in the project thread cmsg_014f6o52E2iAAAgMm9v8hh1wB9XjH3KxkqMAdYRFQj6uZR answering option A in cmsg_014f6o52E2iAAAgMm9v8hh1w3sMckC9ycdew9dwvqNJbPM; see D81. The wire change (handoff D303, Features::DIR_LISTING bit 47) rests on his chat go "Go on arc 2" (cmsg_014f6o52E2iAAAgMm9v8hh1wNtrnLSr7cdo9rznPtFB8zQ, 2026-11-16T16:55:14Z) and this answer; no PR-side comment is required (D82)
- [x] Q71 (2026-11-16, n): Should an http/https link to an origin not yet trusted ask (Cancel, Open once, Always trust)? — answered 2026-11-16: ask unless trusted (D69, [stated]).
- [x] Q77 (2026-11-16, n): Should a non-ASCII (IDN) host in an http, https or ftp link be shown as punycode instead of refused? — answered 2026-11-16 (cmsg_014f6o52E2iAAAgMm9v8hh1wHyAosHLM24RC7WocGZhHzK): "refuse for now"; non-ASCII hosts for http/https/ftp are refused (D69, [stated]); punycode later is a separate decision.
- [x] Q93 (2026-11-26, n; card #1573): Does Nano want the workspace explorer as a right-edge side panel that overlays without reflow (D99), or over the focused block like the TUI, or in a left/right split that reflows? Also: Paper frame for it, dark and light, when the Paper MCP is available. — ANSWERED 2026-11-26T15:38:42Z: right-edge overlay panel [stated], Nano chose "Right-edge overlay panel" over "Over the focused block" and "Reflowing split" for "Where should the GUI workspace panel sit?" (decision cmsg_014f6o52E2iAAAgMm9v8hh1w6HaZSjQSDE1gfaBbYd9BNq); see D99. The Paper-frame part stays open.

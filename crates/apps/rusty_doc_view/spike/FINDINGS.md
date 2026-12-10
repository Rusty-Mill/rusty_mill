# Spike findings (card #1591)

Run by Nano on Beast, 2026-12-10. Date / Windows version / WebView2 version: Windows 11 Pro 10.0.26300, WebView2 158.0.4370.61.
Built clean on first try? No: `icons/icon.ico` was a PNG renamed to `.ico`, so RC.EXE failed with RC2175. Fixed in this PR (real ICO header).

| Question | Result |
|---|---|
| Email sign-in completes in window | yes |
| Google sign-in | does nothing: no refusal message, no navigation |
| Doc renders with diagrams | yes |
| `/artifact/<id>` alone shows | doc with its own chrome: header (home, title, Chat button), Editing/Share toolbar, outline rail, Ask Claude bar. No sidebar, no open chat panel |
| `/artifact/<uuid>` works directly | yes, same doc, no redirect in the log |
| Session survives restart | yes |
| Bot check or challenge loop seen | none |

Off-site link (README step 7): clicking a link to https://www.google.com/ does nothing; `on_navigation` never fires. Likely cause (inferred, not tested): the page asks for a new window and the spike has no new-window handler. The shell (card #1593) handles this with `on_new_window` routed through `decide`.

Verdict: PASS (email route)

Log lines (`[nav]`/`[load]` for the UUID run):

```
[nav] https://claude.ai/artifact/6e9813a0-2c37-4403-9d87-feffb0b2b29d
[load] Started https://claude.ai/artifact/6e9813a0-2c37-4403-9d87-feffb0b2b29d
[load] Finished https://claude.ai/artifact/6e9813a0-2c37-4403-9d87-feffb0b2b29d
```

# Spike findings (card #1591)

Date / Windows version / WebView2 version:
Built clean on first try? (compile fixes, if any):

| Question | Result |
|---|---|
| Email sign-in completes in window | yes / no / loops: |
| Google sign-in | refused (message) / works: |
| Doc renders with diagrams | yes / no: |
| `/artifact/<id>` alone shows | doc only / sidebar / chat chrome: |
| `/artifact/<uuid>` works directly | yes / redirects to short id / fails: |
| Session survives restart | yes / no: |
| Bot check or challenge loop seen | no / yes: |

Verdict: PASS (email route) / PASS (both) / FAIL (revisit live source)
Log lines (`[nav]`/`[load]` for the UUID run):

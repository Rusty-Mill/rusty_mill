---
category: Changed
changelog: The #1318 toy-run script takes an optional TOY_CALL_LOG directory and passes it to the builders as --call-log, after checking the gateway config names the same callLog (#1382).
---
## 2026-12-15 - toy run: optional call-log witness
`TOY_CALL_LOG=<abs dir>` adds `--call-log` to both builder launches, so orch reads the gateway call log after each session and posts host findings (D1136, D1137). Pre-flight stops unless exactly one `lelPolicy` block in the gateway config holds exactly one direct `callLog` that canonicalizes to that same directory; unresolved, missing, ambiguous or mis-scoped values fail closed (fixture-tested offline). Unset, the run is unchanged. No host change is made by the script.

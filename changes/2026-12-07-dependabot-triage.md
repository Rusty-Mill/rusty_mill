---
category: Security
changelog: Triaged the 89 open Dependabot alerts by reachability and proposed a grouped bump plan in docs/dependabot-triage.md.
---
## 2026-12-07 - Dependabot alert triage

- **Security:** `docs/dependabot-triage.md` records every open Dependabot alert
  (89) with ecosystem, severity, direct or transitive, shipped or dev,
  reachability and whether an in-range fix exists. None is both shipped and
  reachable. 82 sit in the frozen Nexus tree and 3 in the local CopilotKit
  demo. It proposes five grouped changes, none applied.
- **Known limitations:** read-only. No dependency, lockfile or alert state
  changed; each bump and any dismissal waits for owner approval.

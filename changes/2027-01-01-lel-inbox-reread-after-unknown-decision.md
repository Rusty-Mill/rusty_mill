---
category: Fixed
changelog: The Let Em Loose inbox re-reads after a decision whose outcome is unknown or stale, instead of leaving a settled item actionable.
---
## 2027-01-01 - Let Em Loose inbox re-reads after an unknown or stale decision

- **Fixed:** a timed-out or otherwise lost `inbox_act` send is now "outcome unknown": the tab says so and re-reads the inbox once, never resending (same rule as the Mill Board write path, `Reply::outcome_unknown`). The client's real stale text (`inbox_act: HTTP 409: stale_rev: ...`) is now classified as stale; it only matched a bare `stale_rev` prefix before. Card #2010.
- **Known limitations:** a dry run that fails is still only shown as refused, because it wrote nothing.

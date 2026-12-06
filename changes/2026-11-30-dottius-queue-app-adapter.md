---
category: Added
changelog: Add an inert Rusty Mill GitHub App queue adapter prototype for review.
---
## 2026-11-30 - Protected queue App adapter

- **Added:** An unregistered prototype for submitting one independently reviewed exact PR head to the existing Rusty Mill protected queue through the App.
- **Validation:** Mocked scope, checks, duplicate-entry and ambiguous-mutation tests. No live credential, host, connector, workflow or ruleset change.

- **Offline caller:** A fixture-only preflight over a private Linux Unix socket rejects wrong peer IDs and invalid requests. It cannot queue PRs. No listener is installed. Live use still needs an authenticated path from Dottius, an authoritative bypass-visible ruleset read, and independent exact-head review and hold evidence.

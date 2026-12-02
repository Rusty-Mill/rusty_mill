---
category: Security
changelog: Refreshed four npm lockfiles and moved the replay-viewer smoke test to puppeteer 25; three of them now audit clean.
---
## 2026-11-29 - Clear npm Dependabot alerts outside Nexus

- **Security:** `npm audit fix` (non-breaking only) on the rusty_tick web app, the copilotkit demo and the rusty_agui conformance suite. The web app and conformance suite now audit clean.
- **Security:** The replay-viewer GL smoke test moves from puppeteer 24 to 25.19, which drops `extract-zip`, `basic-ftp` and the old `zod`. It now audits clean. Puppeteer 25 needs Node 22.12 or later; CI uses Node 22.
- **Known limitations:** The copilotkit demo still has 27 findings, all from `zod` older than 4.6.6 pinned inside `@ag-ui/*` and `@copilotkit/*`. No release of those fixes it yet. Nexus is not changed here: it is frozen and has no CI, so its 83 alerts stay open for a separate decision.

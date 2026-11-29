---
category: Security
changelog: Refreshed six npm and pnpm lockfiles and moved the replay-viewer smoke test to puppeteer 25, clearing most npm Dependabot alerts.
---
## 2026-11-29 - Clear most npm Dependabot alerts

- **Security:** `npm audit fix` (non-breaking only) on the rusty_tick web app, the copilotkit demo and the rusty_agui conformance suite. The web app and conformance suite now audit clean.
- **Security:** The replay-viewer GL smoke test moves from puppeteer 24 to 25.19, which drops `extract-zip`, `basic-ftp` and the old `zod`. It now audits clean. Puppeteer 25 needs Node 22.12 or later; CI uses Node 22.
- **Security:** Nexus (frozen): in-range updates of `undici`, `brace-expansion`, `dompurify`, `katex` and `esbuild` in `pnpm-lock.yaml`. pnpm audit drops from 82 findings to 16.
- **Known limitations:** The copilotkit demo still has 27 findings, all from `zod` older than 4.6.6 pinned inside `@ag-ui/*` and `@copilotkit/*`. No release of those fixes it yet. The 16 Nexus findings left are dev and test tooling (wdio, mocha, happy-dom, eslint) that needs major upgrades, and the Nexus script plugin template still pins `happy-dom` 20. Nexus is frozen and has no CI, so it was not built.

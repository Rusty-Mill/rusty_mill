---
category: Added
changelog: A standalone consumer app proves rusty_render builds from a pinned libs tag outside the monorepo.
---
## 2026-12-17 - UI SDK out-of-tree consumer proof

- **Added:** `crates/libs/ui/rusty_render/consumer`, a gallery app that depends on `rusty_render` by git tag (ADR-0013) with a committed lockfile and renders fixtures to a PPM, plus a `ui-sdk-consumer` CI job (planner-selected, in `required-gate`) that builds and tests it (native and wasm32). Card #1861.
- **Known limitations:** the job fetches the libs tag over the network. `Theme` still comes from `rusty_term_core`; the cost is about 1.4 KB gzip in wasm.

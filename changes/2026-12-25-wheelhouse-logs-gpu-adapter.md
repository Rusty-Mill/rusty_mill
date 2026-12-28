---
category: Added
changelog: "Wheelhouse prints which GPU adapter and backend each tab draws on, once, when its GPU opens (card #1846 follow-up)."
---
## 2026-12-25 - Wheelhouse names its GPU adapter

Card #1846 follow-up to PR 2659. Each Wheelhouse tab prints `wheelhouse: <tab> on the GPU: <adapter (Backend)>` to stderr once, when its GPU opens, next to the existing "on the CPU" line, so a capture says which GPU drew. No new API: it uses `Gpu::adapter_name()` from PR 2659.

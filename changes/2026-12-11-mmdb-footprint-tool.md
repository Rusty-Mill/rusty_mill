---
category: Added
changelog: rusty_multimodal_db gains a footprint example that measures a store's RAM and open, reopen and compact times for paged-records phase M.
---
## 2026-12-11 - rusty_multimodal_db footprint tool (paged phase M)

- **Added:** `examples/footprint.rs` in `rusty_multimodal_db`: `gen` writes a store, `measure` prints one markdown row of VmRSS after baseline, core open, layers and full-text, plus reopen-after-writes and `compact()` time. Kinds: `core`, `memory` (server `Memory` stack plus full-text) and `tick` (two `Ordered` layers). Card #1109.
- **Known limitations:** Linux only. `measure` works on a private copy it makes and removes, so the supplied store is never changed. `tick` measures generated stores only, since the record type is the tool's own.

---
category: Added
changelog: rusty_multimodal_db_engine gains a fallible read path (TryGetById, ForEachRecord, replace_with_old) across every store and layer, for paged record storage (ADR-0139 phase 2).
---
## 2026-11-29 - Paged records phase 2: fallible reads

- **Added:** `generic::query::TryGetById` (`try_get` returns
  `Result<Option<R>, DurabilityError>`), implemented by `BaseStore` and
  `GenericMmapStore` (exact, since their reads cannot fail) and forwarded
  by `Indexed`, `Scanned`, `Symmetric`, `MultiSymmetric`, `NameIndex`,
  `Reversed`, `Ordered` and `MmapScanned`. There is no blanket impl from
  `GetById`, so phase 3's segment store can offer only the fallible read.
- **Added:** `generic::query::ForEachRecord` (`for_each_overlaid`, one pass
  over every live record with every slot overlay applied) and its default
  `generic::query::for_each_by_id`, implemented across the same types.
- **Added:** constructors that build a layer from its inner store's pass:
  `Indexed::from_inner`, `Scanned::from_inner`, `Reversed::from_inner`,
  `Ordered::try_new`, `NameIndex::try_new`,
  `MmapScanned::create_from_inner` and `MmapScanned::open_from_inner`.
- **Added:** `GenericProductionStore::try_get`, `for_each_overlaid` and
  `replace_with_old`, which replaces a record and returns the version it
  replaced under one write lock.
- **Added:** PAGED-T1 on the map layout (`tests/paged_equivalence.rs`): a
  generated sequence of inserts, replaces, deletes, field updates,
  compactions and reopens matches a brute-force oracle after every step.
- **Known limitations:** additive only; every existing API and constructor
  is unchanged, and no consumer is switched to the new path yet. Layer
  writes still read the old record with `get`; moving them onto
  `replace_with_old` comes with phase 3.

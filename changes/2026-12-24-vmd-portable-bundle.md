---
category: Added
changelog: rusty_vmd gains a portable, hash-addressed snapshot bundle with a revision stamp and fast-forward-or-reject import.
---
## 2026-12-24 - rusty_vmd portable snapshot bundle

- **Added:** `Bundle::export` writes a store's documents as plain text with each body's revision hashes and a stamp over the heads. `Bundle::parse` verifies every body hash, the head stamp and a seal over each document's whole lineage, and refuses duplicate paths, so a bundle is readable with no mount or driver. `is_current` and `stamp` detect a stale bundle. `Bundle::import` creates missing documents, advances ones that are an earlier revision, and refuses with `Error::Diverged` (writing nothing) when the destination has other edits. Two new `Error` variants: `Bundle`, `Diverged`.
- **Known limitations:** documents only (no reports); only heads are written on import, so the destination keeps its own revision ids; revisions match by body hash; export refuses paths containing a newline and a document changed mid-read; the seal guards against damage, not against a deliberate rewrite that recomputes it; the writes are not one transaction and need exclusive access, like `copy_documents`. Unlike `copy_documents` (heads only, no stamp, any differing body is a conflict), nothing here touches a file tree or CLI yet.

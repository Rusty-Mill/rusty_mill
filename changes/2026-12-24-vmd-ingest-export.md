---
category: Added
changelog: rusty_vmd can ingest a Claude Doc export (doc.md, manifest, widgets) as versioned documents.
---
## 2026-12-24 - Ingest exporter output into vmd

- **Added:** `rusty_vmd::ingest_export` stores an exporter folder (doc.md, manifest.json, widget files) as documents under one directory, one revision per file; a re-import revises only changed files. Card #1956.
- **Added:** `Error::Export`. Two different widgets with one caption are refused, since the exporter pairs embeds by order and caption and could have swapped them.
- **Known limitations:** UTF-8 files only; reading the folder from disk is the caller's job; the import is not atomic (a store refusing a write mid-way leaves earlier files written; re-import resumes).

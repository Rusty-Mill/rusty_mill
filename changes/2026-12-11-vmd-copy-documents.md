---
category: Added
changelog: Added rusty_vmd::copy_documents, to export documents to plain markdown files and import them back.
---
## 2026-12-11 - rusty_vmd: export and import plain markdown (Mill Board #1589)

- **Added:** `copy_documents` copies the head of every document from one `DocStore` to another. With `rusty_vmd_files` on one side this is export to, and import from, a folder of markdown files, byte for byte.
- **Added:** an offline transfer: the caller needs exclusive access to the destination (nothing is locked). Then an existing document is not overwritten, and unreadable source documents, differing destination bodies, file/directory clashes and names the destination would treat as one entry are refused before the first write.
- **Added:** `PathAliases`, by which each destination states which names are one entry, and `Error::PathAlias`. `FileStore` folds case on Windows and macOS only.
- **Known limitations:** heads only (no history or revision ids), reports are not copied, a destination that refuses a write for its own reasons can leave earlier copies, and all bodies are held in memory. `FileStore` goes by platform, not volume, so a case-insensitive mount elsewhere, Unicode normalization and Windows short names are not detected. Every file in an imported folder is a document, so a binary file fails the import.

---
category: Added
changelog: Added rusty_vmd::copy_documents, to export documents to plain markdown files and import them back.
---
## 2026-12-11 - rusty_vmd: export and import plain markdown (Mill Board #1589)

- **Added:** `copy_documents` copies the head of every document from one `DocStore` to another. With `rusty_vmd_files` on one side this is export to, and import from, a folder of markdown files, byte for byte.
- **Added:** it never overwrites: an unreadable source document, a differing destination body or a file/directory clash is found before the first write, and a rerun is a no-op.
- **Known limitations:** heads only (no history or revision ids), reports are not copied, the writes are not one transaction, and all bodies are held in memory. Every file in an imported folder is a document, so a binary file fails the import.

---
category: Added
changelog: Mill Board names each document's one home and answers `board_where` (card #1782).
---
## 2026-12-12 - Mill Board document homes and board_where

- **Added:** a small registry of documents (project, title, home, copies seen) with `doc_home_set` (needs `project`) and `board_where`, which answers a title, ref or copy path with the home, its current version when a source is configured and the copies seen (no link: the default branch is not verified). A document with no home is flagged `unhomed`; projects the caller cannot read are left out. `/mnt/project-files` can be a copy, never a home. Adds one table (`homes`, schema step 2); nothing existing changes.
- **Known limitations:** the version stays empty until a `Versions` adapter (GitHub path history, artifact version) is wired; no backlinks.

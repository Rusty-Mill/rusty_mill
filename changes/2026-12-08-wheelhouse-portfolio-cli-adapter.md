---
category: Added
changelog: Wheelhouse gains the portfolio-cli adapter for the Portfolio Intelligence tab (read-only, not yet wired to a tab).
---
## 2026-12-08 - Wheelhouse: portfolio-cli adapter

- **Added:** `wheelhouse::portfolio::CliSource` (card #1707, slice 2) runs Portfolio Intelligence's `registry-query` and `agent-query` with a fixed argument vector (no shell), a 30 s timeout and an 8 MiB output cap, and parses the v2 replies. A wrong contract or `schema_version`, or a missing field, fails closed. Exit 2 is partial for `agent-query` only; a derived-file binding mismatch becomes PI's own instruction. Only the first page is read.
- **Known limitations:** not wired to a tab or config yet (slice 3). PI's CLI reads the request by path, so a small non-secret request file is written to the temp directory and removed after each call. Fixtures are hand-written from PI's source at `51a2f4d`, not captured output.

---
category: Added
changelog: Add a manual build and offline smoke gate for a prebuilt native Linux CI image.
---
## 2026-12-06 - Prepare a prebuilt native Linux CI image

- **Added:** A main-only manual workflow builds the CI package set from a pinned Ubuntu base, tests it without network access, and can publish the verified image to GHCR. It does not switch any existing CI job to the image.

---
category: Fixed
changelog: Decision capture design note no longer says the board already authenticates an owner identity (card #1877).
---
## 2026-12-26 - Correct the decision capture design note

- **Fixed:** the owner-identity check is now a stated prerequisite of slice 1 (`owner_authority.rs` is an inert model), and slice 2 no longer names lookup-before-retry, which the note rejects as insufficient.

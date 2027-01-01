---
category: Fixed
changelog: The Mill Board tab no longer offers Move to a read-only credential, and its card hint and waiting toast now match what the keys do.
---
## 2027-01-01 - Mill Board tab: Move gate, Enter hint, waiting toast

- **Fixed:** the open card offers Move (the choice and Right) only to a credential whose `board_whoami` allows it; otherwise the tab says so, as it already did for comments and approvals. The header now reads "Left back, Enter comment, A approve, R refresh" (Enter starts a comment, it does not go back). The toast while a write is out names it: Moving, Commenting or Approving.

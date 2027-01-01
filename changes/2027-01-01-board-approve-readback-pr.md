---
category: Fixed
changelog: The Mill Board tab's merge approval confirm now names the pull request and head, and withholds Approve when the card's refs name several PRs or conflicting heads.
---
## 2027-01-01 - Show the PR in the merge approval readback

- **Fixed:** the Approve readback for a merge (into Done) now shows `Pull request: owner/repo#N` beside the head, both taken from the one fresh `card_get`: the pending filing and the card's `refs` (`pr:` refs, `url:` GitHub pull links, and a head pinned as `pr:owner/repo#N@<head>`). A head from the refs is sent as `pr_head`. Card #2014.
- **Fixed:** more than one pull request, or heads that conflict between refs and pending filings, withholds Approve; the tab never picks.
- **Known limitations:** the board's own refs carry no head for a plain `pr:` ref, so the head still comes from a pending filing unless a ref pins one.

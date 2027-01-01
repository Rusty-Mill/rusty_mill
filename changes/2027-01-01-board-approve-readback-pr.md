---
category: Fixed
changelog: The Mill Board tab's merge approval confirm now names the pull request and head, and withholds Approve when the card's refs name several PRs or conflicting heads.
---
## 2027-01-01 - Show the PR in the merge approval readback

- **Fixed:** the Approve readback for a merge (into Done) now shows `Pull request: owner/repo#N` beside the head, both taken from the one fresh `card_get`: the pending filing and the card's `refs` (`pr:` refs, `url:` GitHub pull links, and a head pinned as `pr:owner/repo#N@<head>`). A head from the refs is sent as `pr_head`. Card #2014.
- **Fixed:** a merge confirm needs exactly one canonical PR (`owner/repo#N`) and one full head (40 or 64 lowercase hex) from that read. None, several, malformed, abbreviated or conflicting ones withhold Approve; the tab never picks or repairs.
- **Known limitations:** the board's own refs carry no head for a plain `pr:` ref, so the head still comes from a pending filing unless a ref pins one.

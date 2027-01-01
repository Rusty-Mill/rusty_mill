---
category: Fixed
changelog: The Mill Board tab's merge approval confirm now names the pull request and head, and withholds Approve when the card's refs name several PRs or conflicting heads.
---
## 2027-01-01 - Show the PR in the merge approval readback

- **Fixed:** the Approve readback for a merge (into Done) now shows `Pull request: owner/repo#N` beside the head, from one fresh `card_get`: the PR from the response's top-level `refs` (`pr:` refs and GitHub pull `url:` refs), the head only from the pending filing. Card #2014.
- **Fixed:** a merge confirm needs exactly one canonical PR and one full head (40 or 64 lowercase hex). None, several, malformed, abbreviated or conflicting ones withhold Approve; the tab never picks or repairs, and never reads a head from a ref (the board writes none).
- **Known limitations:** a merge card with no pending filing offers no Approve in the tab; the board's own "a merge approval needs pr_head" refusal stands.

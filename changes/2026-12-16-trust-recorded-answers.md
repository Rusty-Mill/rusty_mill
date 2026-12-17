---
category: Changed
changelog: Project experts and their callers reuse Nano's recorded answers instead of asking him again.
---
## 2026-12-16 - Trust recorded answers (D1161)

- **Changed:** `CLAUDE.md` gains "Nano's answers: record once, reuse": which sources show an answer is Nano's (a decision-card tap, his message in the Claude app read by id, his message copied into a coordinator relay, his own Mill Board identity), which are only pointers (a `baileyrd` GitHub comment, an agent summary or memory), and a check of remind-me before asking him. The six project experts point to it. Sessions no longer ask him to repeat an answer as a GitHub comment.
- **Known limitations:** review, merge and owner gates and the head-bound approval check are unchanged. Instructions kept outside this repository, such as the merge reviewer's, need their own change.

---
category: Added
changelog: Mill Board can run the merge watch without the GitHub issue sync (`issue_sync: false`, or untick "Mirror cards to GitHub issues" in Settings).
---
## 2026-12-10 - Mill Board can watch merged PRs without mirroring issues

- **Added:** `issue_sync` in the GitHub settings file and `settings_github_set`, with a checkbox in Settings > GitHub. Off, the sync thread only runs the merge watch: no issue is read, made or changed. Setting up the sync no longer has to create an issue for every card. On by default, so existing setups behave as before.
- **Known limitations:** a repository is still required in the settings, though the watch reads every registered one. A board older than this change refuses to start on a `github.json` that has `issue_sync: false` and has no watch-only mode: before rolling back, move the file to a private backup and unset `MILL_BOARD_GITHUB_REPO` and `--github-repo`, so the older board does not start mirroring (see the crate README).

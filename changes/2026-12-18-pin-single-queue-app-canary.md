---
category: Changed
changelog: Pin the manual GitHub App canary to one independently reviewed docs-only commit.
---
## 2026-12-18 - Single-target queue App canary

- **Changed:** The manual queue pilot preflight accepts exactly one PR number, commit, same-repository branch, and one added change fragment. The existing read-only installation check is unchanged. Branch protections and the existing queue route are unchanged.
- **Known limitations:** The canary requires separate owner authorization and a protected environment approval. It is not a general-purpose or unattended queue route. Native merge-group correlation is a separate evidence question.

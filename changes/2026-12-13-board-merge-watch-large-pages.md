---
category: Fixed
changelog: Mill Board's merge watch and GitHub sync read responses over 1 MiB, so busy repositories are no longer skipped.
---
## 2026-12-13 - Mill Board reads large GitHub pages

- **Fixed:** a page of 100 closed pull requests with their descriptions is larger than the HTTP client's 1 MiB default, so the merge watch failed on those repositories with "http body exceeded the maximum allowed size". The GitHub adapters now read up to 32 MiB per response.

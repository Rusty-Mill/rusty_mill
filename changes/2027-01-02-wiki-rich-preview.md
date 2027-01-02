---
category: Added
changelog: rusty_wiki previews unsaved Markdown beside the source and shows mount output as literal code.
---
## 2027-01-02 - Rich text in the wiki editor and mount window

- **Added:** Wide editor windows show a separately scrollable preview including flat lists and quotes. The preview reuses unchanged block layouts and limits rendering to the viewport and its edges. The mount log uses a monospace code block. Native and WASI tests check both views against the same pixel fingerprints.
- **Known limitations:** The wiki preview supports a Markdown subset up to 64 KiB and 1,000 lines. The Wheelhouse editor tab and Nexus parser integration are still pending (Refs card #1867).

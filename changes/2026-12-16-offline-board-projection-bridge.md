---
category: Added
changelog: Bridge authenticated P1A library reads into the offline observation adapter.
---
## 2026-12-16 - Offline Board projection bridge

- **Added:** exact native PR/head/base/card/revision binding and a closing read
  around the existing complete P1A projection checks, with an actual Rust-to-Python
  service-entry regression using a disposable read-only identity.
- **Known limitations:** no production endpoint, identity, credential, declaration
  or caller is installed; an unavailable authenticated library port stays unknown.

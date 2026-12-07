---
category: Security
changelog: "`docs/security/review-pending.md`: inventory of crates marked \"review pending\", the review CONTRIBUTING requires for each, and a proposed order (Mill Board #29). Report only."
---
## 2026-12-07 - Review-pending crates: inventory and review order

- **Added (docs):** `docs/security/review-pending.md` lists every crate marked "review pending" (the four native-crypto crates and `rusty_multimodal_db`'s metrics listener), what each does, its exposure, last change, model family and review on record, and proposes an independent-review order.
- **Finding:** the crypto labels are stale (the owner attested the reviews on 2026-10-23), while four later consumers (mux datagram sealing, mux pairing tokens, Mill Board approval receipts, mux parked screens) have no review on record.
- **Known limitations:** report only; no label, gate, config or code changed. Authorship is read from commit trailers, since every commit posts as the owner's account.

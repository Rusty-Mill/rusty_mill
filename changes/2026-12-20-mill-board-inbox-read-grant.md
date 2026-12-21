---
category: Security
changelog: Mill Board inbox reads need the new inbox_read grant, and an agent can only file an inbox decision for the owner to make.
---
## 2026-12-20 - Mill Board: inbox read grant, acting on the owner's word

- **Security:** `inbox_list`, `lel_claims`, `lel_spend` and `inbox_act` with `dry_run` now need the new `inbox_read` capability, granted in Settings by a person (never through a connector), or the owner's own signed-in admin credential. A connector's agent never counts as the owner, whatever its role holds, so `admin` on the builder role no longer opens the inbox (card #1872).
- **Security:** a real `inbox_act` needs the owner's own sign-in. An agent holding `approve` can only file a decision, with the owner's words as `verbatim` and `source` (one item per call), which is recorded on the card and answered `pending`; nothing is sent to BBP and the owner decides it himself. The words are an audit note, not proof, so sending on a relayed yes waits for a verified owner receipt.
- **Known limitations:** the owner confirms a pending item by deciding it again on the board; there is no separate confirm button. Existing connector roles lose inbox reads until a person grants `inbox_read`.

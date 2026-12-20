---
category: Security
changelog: Mill Board inbox reads need the new inbox_read grant, and an agent's real inbox decision needs approve plus the owner's recorded words.
---
## 2026-12-20 - Mill Board: inbox read grant, acting on the owner's word

- **Security:** `inbox_list`, `lel_claims`, `lel_spend` and `inbox_act` with `dry_run` now need the new `inbox_read` capability, granted in Settings by a person (never through a connector), or the owner's own signed-in admin credential. A connector's agent never counts as the owner, whatever its role holds, so `admin` on the builder role no longer opens the inbox (card #1872).
- **Security:** a real `inbox_act` needs the owner's own sign-in, or `approve` with the owner's words as `verbatim` and `source` (one item per call, rev-fenced). The words are recorded on the card. A reversible decision that drops nothing is sent; an irreversible one, one of unknown reversibility, or one that drops acted-on work is filed pending (`pending` in the answer) until the owner makes the same call himself.
- **Known limitations:** the owner confirms a pending item by deciding it again on the board; there is no separate confirm button. Existing connector roles lose inbox reads until a person grants `inbox_read`.

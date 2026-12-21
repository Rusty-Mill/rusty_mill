---
category: Added
changelog: Wheelhouse LEL tab can Reject, Choose and Approve a reversible claim from the window, each dry run first then a confirm.
---
## 2026-12-20 - Wheelhouse LEL tab: Reject, Choose and reversible Approve

- **Added:** `A` opens a confirm for the selected decision: Approve (reversible claims get the same Cancel-first popover as irreversible ones, without the irreversibility wording), or a pick of candidate on a taste call. Reject is a button in the popover; a whole-task stop asks for its reason in the tab (Enter sends, Esc cancels). Every action goes `dry_run` first through `Write::InboxAct`; Esc is Cancel. Stale-rev handling and "Enter never approves" are unchanged. Card #1869 (Nano chose the mirrored-confirm option on the decision card).
- **Known limitations:** `R` stays "read again" (it is the window's refresh key), so Reject is a popover button and not its own key. Frames are the existing popover; no new visual design (Q1044). Real acts will need the credential split of #1872.

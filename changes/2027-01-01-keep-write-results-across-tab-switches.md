---
category: Fixed
changelog: Mill Board and inbox tabs keep a sent write's answer when the tab is hidden and show it on reopen.
---
## 2027-01-01 - Keep write results across tab switches

- **Fixed:** hiding the Mill Board or let-em-loose inbox tab no longer drops a write already sent. The board's answer (posted, refused, stale or unknown) is settled when it lands and said on reopen, after the re-read that opening makes. Nothing is resent; the inbox refuses a second decision while the first is unanswered, and a Reject whose dry run returns after the tab was hidden is not sent but reported ("Decide again").
- **Known limitations:** a Reject left at its dry run is reported, not sent on Nano's behalf while the tab is hidden.

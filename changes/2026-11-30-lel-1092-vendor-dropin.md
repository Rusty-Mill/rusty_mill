---
category: Fixed
changelog: The Let Em Loose inbox board unit check accepts Fedora's stock all-service systemd drop-in.
---
## 2026-11-30 - Let Em Loose #1645: accept Fedora's 10-timeout-abort.conf in the board unit check

- **Fixed:** `1092-board-lib.sh` `unit_effective_check` refused BaileyAi's unit because Fedora's systemd ships `/usr/lib/systemd/system/service.d/10-timeout-abort.conf` (TimeoutStopFailureMode=abort) for every service, so `1645-expose-inbox.sh` stopped at its guard reinstall. That exact path is now allowed beside the script's own drop-in, but only while its content is the stock `[Service]` / `TimeoutStopFailureMode=abort` (comments aside) and systemd reports no pending daemon reload; any other drop-in, including an `/etc` one of the same name, is still refused, and every other unit property is still compared.

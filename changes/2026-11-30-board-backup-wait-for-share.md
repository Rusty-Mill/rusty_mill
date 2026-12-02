---
category: Fixed
changelog: Mill Board backup waits for a stale network share to show its directory before shipping.
---
## 2026-11-30 - Mill Board backup waits for a stale share

- **Fixed:** `backup.sh ship` failed with `rsync: mkdir ... No such file or directory` on the first run after hours idle, when the CIFS share under `/mnt/beast` looked empty (the mount check passes anyway, since the directory beneath is always a mount point). For a local destination it now retries up to `MILL_BOARD_BACKUP_WAIT_TRIES` (3) times, `MILL_BOARD_BACKUP_WAIT_SECS` (10) apart, until the directory and, when `MILL_BOARD_BACKUP_REQUIRE_FILE` is set, the marker file are both visible, then refuses before rsync or prune with a clear message. An rsync `host:path` destination is not checked.
- **Known limitations:** this covers a slow reconnect only, not a share that was never mounted (boot mount ordering, #1654); a share that stays empty longer than about 20 s still fails the run; the next timer run retries.

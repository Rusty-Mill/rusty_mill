---
category: Fixed
changelog: The Mill Board backup refuses to ship to a mount point that is not the real share.
---
## 2026-11-30 - Mill Board backup marker guard (#1654)

- **Fixed:** `MILL_BOARD_BACKUP_REQUIRE_MOUNT` used `mountpoint`, which passes for a bind mount of an empty local folder (what remindme saw after the 2026-11-30 reboot). New `MILL_BOARD_BACKUP_REQUIRE_FILE` makes `ship` refuse unless a marker file kept on the share exists.
- **Known limitations:** The host mount on Proxmox is not fixed by this change; set the marker in `backup.env` after creating it on the share.

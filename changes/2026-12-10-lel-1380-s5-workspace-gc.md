---
category: Added
changelog: Workspace sessions hold a reservation, refuse under a free-space floor, and `rusty_orch workspace gc` cleans up (#1380 S5).
---
## 2026-12-10 - Workspace reservations, floor and gc (#1380 S5)

- **Added:** each `--workspace` session holds a `state` reservation (`reserved`, `running`, `finalizing`, `finished`; owner pid, start time, boot id) from before its first file until its witness is recorded, and removes its own dir at the end, only once its agent is confirmed gone and its terminal row saved. `builder run --free-floor-bytes <n>` (default 40 GiB, D258) refuses a session when the filesystem has less free. `rusty_orch workspace gc` collects finished or recoverably stale sessions (owner gone, cgroup empty, row ended), lists stale ones whose row is not ended, removes views unused for 24 h that no session names (D259), and repacks the base only when no session remains.
- **Changed:** `1318-toy-run.sh` passes `--workspace "$TOY_WORKSPACE"` to both builders when that variable is set.
- **Known limitations:** `free_floor_bytes` is a flag, not a per-project config field, so no config schema changes; gc runs by hand (a timer is a host write); a hard per-session disk total waits for #1412.

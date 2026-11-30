---
category: Security
changelog: lel-jail enters its own user, mount, IPC and UTS namespaces whose root holds only the jail's roots, so paths outside them (the mux socket, the token, orch's signing key) don't exist inside (#1412 S1, D282).
---
## 2026-11-30 - lel-jail: namespaces, and a root with only the jail's roots (#1412 S1, D282)

- **Security:** after its checks, `lel-jail` enters new user, mount, IPC and UTS namespaces. The user namespace maps only the launching user, to itself. The new root is a read-only tmpfs. Each root and the cwd are bound into it from the object `lel-jail` pinned and checked, at the path that object resolved to, and only if that path still holds the same object (device and inode). A swap after the check refuses the launch. Names that resolved elsewhere, such as `/bin` on a merged-usr host, are linked. `/proc` is always bound so the helper can reach its handles; Landlock still refuses it to the agent unless it is a root. Everything else, including the mux's runtime directory, the token file and orch's signing key, doesn't exist inside. This completes mux-hosted-agents-design §4's "socket path doesn't exist" test. Landlock, seccomp and rlimits are unchanged (D107), and `jail.json` gains no field.
- **Changed:** the agent's cwd is now the name of its bound directory, not a `/proc/self/fd` link. Setup errors reach the status file through a handle opened before the namespace hides its path. The swap test now expects a refused launch.
- **Added:** `rusty_libc::mount` with `unshare`, `mount`, `umount2` and `pivot_root`, plus their syscall numbers on x86_64 and aarch64.
- **CI:** the confined acceptance job turns off Ubuntu's `kernel.apparmor_restrict_unprivileged_userns`, which refuses mounts in an unprivileged user namespace. It also runs `orch-jail`'s own launch suite under its provisioned cgroup. With `LEL_TEST_CGROUP` set, a test whose prerequisite is missing fails instead of skipping, so a green run means the jail tests ran.
- **Known limitations:**
  - `lel-jail` now fails closed (exit 125) on a host that refuses unprivileged user namespaces. Check `kernel.unprivileged_userns_clone` and `kernel.apparmor_restrict_unprivileged_userns` before deploying.
  - Files owned by other users, root included, show as `nobody` inside.
  - There is no network or PID namespace yet. The network stays the host's until gateway-only egress ships with its model route (§9 steps 4 and 5). A PID namespace needs an init process to reap and forward signals, so it gets its own slice. Overlay mounts (§9 step 2) wait for #1380.

//! The jail an orch-launched agent runs in when a mux block hosts its pty
//! (Let Em Loose D104, mux-hosted-agents-design.md §2 step 5 and §4).
//!
//! orch writes a [`JailFile`] to `<dir>/builders/<claim>/<n>/jail.json` and
//! asks the mux to run `lel-jail <jail.json>` on a pty, with the slot lock
//! on fd 3 and an ACP socket on fd 4. `lel-jail` joins the session's
//! cgroup, keeps only fds 0-4, then confines itself with rusty_sandbox
//! (Landlock, seccomp refusing every socket but IPv4/IPv6, rlimits) and
//! execs the agent. Before that it moves into its own user, mount, IPC and
//! UTS and PID namespaces, whose root holds only the spec's roots ([`ns`], #1412);
//! the rest of the #726 layers come later behind the same file (D107).

//!
//! Linux only: a jail spec names Linux paths (`/sys/fs/cgroup/...`, roots
//! Landlock confines), and `rusty_sandbox` judges them by the host's path
//! rules, so the spec and the launcher are built for Linux and nowhere
//! else (D107). Elsewhere `lel-jail` refuses with exit code 125.

#[cfg(target_os = "linux")]
pub mod spec;

#[cfg(target_os = "linux")]
pub mod launch;

#[cfg(target_os = "linux")]
pub mod ns;

#[cfg(target_os = "linux")]
pub mod init;

#[cfg(target_os = "linux")]
pub mod net;

#[cfg(target_os = "linux")]
pub use spec::{
    Bind, FileLimits, FileNet, FileToken, JailFile, JailSpec, Net, Resolved, Token, CGROUP_ROOT,
};

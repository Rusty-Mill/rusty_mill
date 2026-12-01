---
category: Security
changelog: lel-jail runs the agent as PID 2 in its own PID namespace, under an init that reaps orphans; group signals reach the agent alone and its exit status comes back through the launcher (#1412).
---
## 2026-11-30 - lel-jail: the agent's own PID namespace (#1412)

- **Security:** `lel-jail` now unshares a PID namespace along with its user, mount, IPC and UTS namespaces. The launcher forks the namespace's init (PID 1), and the init forks the agent (PID 2). Its process IDs are its own: unless the jail lists `/proc` as a root, it can't see host processes (see the limitation below). When the init exits the kernel kills everything left inside.
- **Changed:** the init reaps every orphan the agent leaves and exits with the agent's status. The launcher, outside the namespace, exits with the same status: the exit code, or 128 plus the signal that killed it. So the mux sees the agent's exit as before.
- **Changed:** the mux signals a block's whole process group (C76), and so does the pty. The init ignores SIGHUP, SIGINT, SIGQUIT, SIGTERM and SIGTSTP; the launcher ignores the last four and blocks SIGHUP. So those reach the agent alone. orch's `term` keeps its grace period, and a Ctrl-C during takeover interrupts the agent. The agent resets them to the default before it execs. The init dies with the launcher (`PR_SET_PDEATHSIG`), and `cgroup.kill` still ends all three.
- **Changed:** closing the pty's master sends `SIGHUP` to the session leader alone, which is now the launcher. The launcher passes a hang-up sent by the kernel on to its process group, where only the agent acts on it. A `SIGHUP` that a process sent the group already reaches the agent and isn't sent twice. The init also refuses to start the agent if the launcher died before `PR_SET_PDEATHSIG` was set. The launcher sets up its signal watch before it starts the init and fails the launch if it can't; if the watch breaks later, it kills the init, which ends the jail, and exits 125.
- **Known limitations:** `/proc` is the host's, bound in, so a process that is allowed to read it sees host PIDs there. Landlock still refuses it unless it is a root.

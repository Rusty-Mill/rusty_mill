# Spike C36: live re-exec with PTY adoption

Card #1011. Paper and measurement only; no server code changes. **Recommendation: do not build
it now** (Q135 asks Nano for the yes or no).

## What users lose today

After `rusty-mux-ctl server stop` (C36b) and a start, the C45 store gives back sessions,
windows, layouts, names and each block's screen, **held read-only**. Running programs end with the
server, and `terminal.rerun` (C45, `Ctrl-] r`) starts a held block's command again. A shared
server's other users lose their running programs too.

## Measured (2026-12-07, Linux, release build of main d65992fb)

One server on a temp socket and state directory; N sessions, each with one block running
`sleep 1000`. Stop with `server stop`, start a new server on the same state, time to its first
answered `list`. One run each, a cloud container, so read the order of magnitude only.

| Blocks | Stop (save, hang up) | Restart to first answer | Sessions restored | Programs alive after |
|---|---|---|---|---|
| 1 | 6 ms | 7 ms | 1 of 1 | 0 |
| 10 | 13 ms | 7 ms | 10 of 10 | 0 |
| 50 | 42 ms | 14 ms | 50 of 50 | 0 |

Every restored block read `state=exited` (held). So the cost of today's path is **time: tens of
milliseconds, not a concern; state: nothing but the running programs.** Screens here were nearly
empty; a full 10k-line scrollback (16 MB per block, spike 5) lengthens the save and the restore
roughly with bytes, and C28 sealing adds a cipher pass. Not measured: that, and Windows.

## Mechanism on Linux

`execve` keeps the process id, so children keep this process as their parent and `waitpid` and
SIGCHLD keep working. The plan, if built:

1. On a `server upgrade` request (a new Shutdown-like message, owner account only), save the C45
   store as `stop` does, then write a small **handoff table**: block id, pty master fd number,
   child pid, size, hold and ownership state.
2. Clear `FD_CLOEXEC` on each pty master and the listening socket, set an environment variable
   naming the table, and `execve` the new binary (found from `/proc/self/exe` after the install
   replaced it).
3. The successor reads the store, then the table, and for each block adopts the master fd in
   place of starting a program. The runtime (epoll, timers, threads) is rebuilt, never
   inherited, since `rusty_tokio` fds are close-on-exec.
4. Clients are **dropped and reconnect** (S4c reconnect exists); a connection's state (TLS,
   noise, UDP) does not cross. Keeping them open needs a per-transport format, so it stays out.

State that must cross: the table above, the C28 key file path (already on disk), leases and
shares (re-asked on reconnect, so not carried), and any bytes in a master's kernel buffer (the
kernel keeps them). State that cannot: a block's VT parser mid-sequence (the screen is restored
from the store, so a sequence split by the exec is lost) and the output between the save and the
exec (a short window, closed by stopping reads first).

## Mechanism on Windows

There is no exec. A successor must be a new process that receives handles by
`DuplicateHandle`, and the programs' console belongs to **our in-process conhost** (own host is
the default, #1403), whose state (screen, input queue) lives in the server's memory. Surviving
an upgrade would first need the console host split into a process that outlives the server. That
is a separate project, not a C36 slice. ConPTY has the same limit. Windows would keep today's
behaviour.

## Failure modes

| Failure | Result |
|---|---|
| `execve` fails (no new binary, permissions) | Old server keeps running; the request answers `Failed`. Safe. |
| Successor cannot read the table (format skew) | Programs are orphaned with their masters closed: **they die**, as today, but without a clean hang-up. Needs a table version and a refusal before exec when the new binary says it cannot read it (ask `--describe-handoff` first). |
| Successor crashes after adopting | Same as a server crash today, with the extra risk that adopted programs now die with it. |
| Store schema newer than the old server's | Not new; C45 already versions the store. |
| Two servers on one socket | Prevented by the socket name lock; the table is owned by the exec chain. |

## Size and cost

Linux: M. A handoff table and its version, adoption in place of launch in `Block` start, the
pre-exec check, `server upgrade` in ctl and proto (a new message and Features bit), the
`rusty_tokio` rebuild path, and tests that upgrade a server holding a running program (a real
exec of a test binary). Ongoing cost: every new block field must be added to the table, and a
test must fail when one is missing. Windows: L, behind the conhost split, not recommended.

## Who it would help

- A **personal server** whose owner upgrades: C45's held screens plus `Ctrl-] r` cover most
  work (a build, a shell with history); a long agent run is the exception.
- **LEL agents** (owned blocks): orch already relaunches and owns the block (C46, D87); an upgrade
  mid-run costs a relaunch, and C78's hold keeps the last output.
- A **shared server**: the same, for several users at once. This is the one place the loss is
  large, and the server is upgraded rarely and on a schedule (`server stop` at a quiet time).

## Recommendation

Do not build. Restart is fast, nothing but program liveness is lost, the loss is covered by
re-run and by agents' own relaunch, the Windows side is a separate large project, and every
future block field adds a handoff obligation. Revisit if a real upgrade ever costs someone a run
they could not redo (then Linux only, slice 1: table, adoption, `server upgrade`).

## Open

- **Q135** Build live re-exec? Recommended: **no**, for the reasons above. Nano's yes or no is
  recorded on card #1011.

# Running `builder reconcile` on a schedule (card #1635)

`rusty_orch builder reconcile` is a one-shot (D398): it ends the sessions a crash
left stuck, prints one line per decision, and exits. It never loops, so something
outside orch has to run it. This note shows one way: a systemd timer. Orch
itself stays free of a scheduler and a long-lived process.

**Status: an example, not approval.** Nothing here is installed, enabled or run by
the repository, and reading this note is not permission to enable a live timer. An
operator who wants one decides that, on their own host, for their own board. The
design note's §6 step 0 ("on orch start and on a timer") describes a plan; this
note does not change what that plan says has shipped. There is **no orch startup
hook**: the timer below is an operator-managed user unit, and `OnBootSec` only
runs one pass after the user manager starts.

Linux only, like the command. Run it as the **same user and state dir** as the
launcher, since it takes the store lock and reads the same keyed table.

## Units

`~/.config/systemd/user/orch-reconcile.service`:

```ini
[Unit]
Description=Reconcile stuck rusty_orch builder sessions

[Service]
Type=oneshot
ExecStart=/path/to/rusty_orch builder reconcile /path/to/config.json \
  --dir /path/to/bbp-dir --task TASK \
  --state /path/to/orch-state --mux-ctl /path/to/rusty-mux-ctl
```

Add `--mux-socket PATH` if the mux is not at its default socket.

`~/.config/systemd/user/orch-reconcile.timer`:

```ini
[Unit]
Description=Reconcile stuck rusty_orch builder sessions every 5 minutes

[Timer]
OnBootSec=1min
OnUnitInactiveSec=5min

[Install]
WantedBy=timers.target
```

Enable with `systemctl --user enable --now orch-reconcile.timer`; read the
decisions with `journalctl --user -u orch-reconcile.service`.

## Why these choices

- **`OnUnitInactiveSec`, not `OnUnitActiveSec` or a wall-clock time:** it is
  relative to when the service last *deactivated* (finished), so the next pass
  starts 5 minutes after the previous one ends. `OnUnitActiveSec` is relative to
  activation (start) and would not wait for a slow pass. `OnBootSec` supplies the
  first activation. A oneshot service is also never started twice at once.
- **5 minutes:** a stuck row only holds an admission slot until the pass. The pass
  is idempotent and each change is a compare-and-set, so a shorter interval costs
  mux look-ups and nothing else. Tune freely.
- **`OnBootSec`:** a crash is usually followed by a restart, so the first pass runs
  soon after the user manager starts. It is not an orch startup hook.
- **A failing pass is not retried specially.** An unreachable mux leaves rows as
  they are (absence is never guessed), and the next tick tries again.
- **Cron works the same:** `*/5 * * * * <the ExecStart command>`; use `flock -n` to
  avoid overlap.

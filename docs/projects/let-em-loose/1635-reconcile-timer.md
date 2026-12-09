# Running `builder reconcile` on a schedule (card #1635)

`rusty_orch builder reconcile` is a one-shot (D398): it ends the sessions a crash
left stuck, prints one line per decision, and exits. It never loops, so something
outside orch has to run it. This note gives that something: a systemd timer. Orch
itself stays free of a scheduler and a long-lived process.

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
OnUnitActiveSec=5min

[Install]
WantedBy=timers.target
```

Enable with `systemctl --user enable --now orch-reconcile.timer`; read the
decisions with `journalctl --user -u orch-reconcile.service`.

## Why these choices

- **`OnUnitActiveSec`, not a wall-clock time:** the next run is 5 minutes after the
  last one *finished*, so passes never overlap. A oneshot service is also never
  started twice at once.
- **5 minutes:** a stuck row only holds an admission slot until the pass. The pass
  is idempotent and each change is a compare-and-set, so a shorter interval costs
  mux look-ups and nothing else. Tune freely.
- **`OnBootSec`:** a crash is usually followed by a restart; the first pass runs
  soon after boot, the design's "run on orch start".
- **A failing pass is not retried specially.** An unreachable mux leaves rows as
  they are (absence is never guessed), and the next tick tries again.
- **Cron works the same:** `*/5 * * * * <the ExecStart command>`; use `flock -n` to
  avoid overlap.

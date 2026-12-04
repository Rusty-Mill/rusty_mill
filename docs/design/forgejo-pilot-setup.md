# Forgejo pilot: setup on Hive (cards #1672, #1681)

Steps Nano runs on Hive (Fedora Server 45, bash). Each step is one paste. The design and
its limits are in [forgejo-pilot.md](forgejo-pilot.md); this page only installs them.
Nothing here touches GitHub except one read-only token (step 17). Hive is also the dev
host, so nothing below touches Nano's own user, home or sign-ins.

Sources, read 2026-12-02 and 2026-12-04: [Forgejo Docker install (v15)](https://forgejo.org/docs/v15.0/admin/installation/docker/),
[Podman Quadlet](https://docs.podman.io/en/latest/markdown/podman-systemd.unit.5.html),
[runner binary install](https://forgejo.org/docs/latest/admin/actions/installation/binary/),
[runner registration (v15)](https://forgejo.org/docs/v15.0/admin/actions/registration/),
[runner configuration](https://forgejo.org/docs/latest/admin/actions/configuration/).
Key names marked *(check)* were not on those pages; confirm them in the config file that
`forgejo-runner generate-config` writes, which documents every key.

## A. Disk, users and directories

Hive's install left root at 15 GB (7.7 GB free on 2026-12-04) with 936 GB of the volume
group unallocated, which is too small for rootless images and Rust build output. This
step grows root for Nano's own dev use and gives the pilot its own volume, so the pilot
cannot fill Hive's root.

1. Grow root to 100 GB and create a 400 GB `pilot` volume mounted at `/srv/forgejo-pilot`
   (the rest, about 450 GB, stays free in the volume group). Growing root cannot be
   undone (XFS does not shrink), but it only uses space that was idle:
```bash
sudo lvextend -r -L 100G /dev/fedora/root
sudo lvcreate -n pilot -L 400G fedora
sudo mkfs.xfs /dev/fedora/pilot
sudo mkdir -p /srv/forgejo-pilot
echo '/dev/fedora/pilot /srv/forgejo-pilot xfs defaults,nofail 0 0' | sudo tee -a /etc/fstab
sudo systemctl daemon-reload && sudo mount /srv/forgejo-pilot
sudo semanage fcontext -a -e /home /srv/forgejo-pilot && sudo restorecon -R /srv/forgejo-pilot
df -h / /srv/forgejo-pilot
```
   The `semanage` line gives the pilot volume the same SELinux labels as `/home`, which
   rootless Podman expects *(check: needs `policycoreutils-python-utils`; if
   a job or container hits a permission error, `sudo ausearch -m avc -ts recent` shows
   the denial)*.
2. Create the three service users with their homes on the pilot volume, none with sudo or
   GitHub credentials, plus the cache directory the runners may mount:
   `for u in forgejo forgejo-ci forgejo-bridge; do sudo useradd --create-home --home-dir /srv/forgejo-pilot/$u $u; done && sudo mkdir -p /srv/forgejo-pilot/cache && sudo chown forgejo-ci: /srv/forgejo-pilot/cache && sudo restorecon -R /srv/forgejo-pilot`
3. Let the service users run user services without a login:
   `sudo loginctl enable-linger forgejo forgejo-ci forgejo-bridge`

## B. Forgejo 15 LTS and PostgreSQL as Quadlets

4. In this shell, define the helper that runs a command as `forgejo` (rerun in every new shell):
   `FJ="sudo -u forgejo -H env XDG_RUNTIME_DIR=/run/user/$(id -u forgejo)"`
5. Create the database password as a Podman secret, so it is in no file:
   `$FJ sh -c 'cd && openssl rand -hex 24 | podman secret create fp-db-pass -'`
6. Save the Quadlet files (one pod, two containers, three named volumes) in
   `/srv/forgejo-pilot/forgejo/.config/containers/systemd/`:

```bash
D=/srv/forgejo-pilot/forgejo/.config/containers/systemd
sudo -u forgejo mkdir -p $D
sudo -u forgejo tee $D/forgejo-pilot.pod >/dev/null <<'EOF'
[Pod]
PodName=forgejo-pilot
PublishPort=127.0.0.1:3000:3000
PublishPort=127.0.0.1:2222:2222
EOF
for v in fp-db-data fp-data fp-conf; do printf '[Volume]\n' | sudo -u forgejo tee $D/$v.volume >/dev/null; done
sudo -u forgejo tee $D/fp-db.container >/dev/null <<'EOF'
[Container]
ContainerName=fp-db
Image=docker.io/library/postgres:16
Pod=forgejo-pilot.pod
Environment=POSTGRES_USER=forgejo
Environment=POSTGRES_DB=forgejo
Secret=fp-db-pass,type=env,target=POSTGRES_PASSWORD
Volume=fp-db-data.volume:/var/lib/postgresql/data
PodmanArgs=--memory=1g

[Service]
Restart=on-failure
TimeoutStartSec=900

[Install]
WantedBy=default.target
EOF
sudo -u forgejo tee $D/fp-forgejo.container >/dev/null <<'EOF'
[Unit]
Requires=fp-db.service
After=fp-db.service

[Container]
ContainerName=fp-forgejo
Image=codeberg.org/forgejo/forgejo:15-rootless
Pod=forgejo-pilot.pod
Environment=FORGEJO__database__DB_TYPE=postgres
Environment=FORGEJO__database__HOST=127.0.0.1:5432
Environment=FORGEJO__database__NAME=forgejo
Environment=FORGEJO__database__USER=forgejo
Environment=FORGEJO__security__REVERSE_PROXY_TRUSTED_PROXIES=127.0.0.0/8,::1/128
Secret=fp-db-pass,type=env,target=FORGEJO__database__PASSWD
Volume=fp-data.volume:/var/lib/gitea
Volume=fp-conf.volume:/etc/gitea
PodmanArgs=--memory=1g

[Service]
Restart=on-failure
TimeoutStartSec=900

[Install]
WantedBy=default.target
EOF
```

   Named volumes avoid the bind-mount ownership problem rootless images hit *(check: first
   start must leave `/var/lib/gitea` writable by the image's user; if Forgejo logs a
   permission error, stop and report it)*. They live in `~forgejo`, which is the "own data
   volume" and is gone with the user.
7. Start them. Quadlet also enables them, so the server comes back after a reboot:
   `sudo systemctl --user -M forgejo@ daemon-reload && sudo systemctl --user -M forgejo@ start fp-forgejo.service`
   If a unit fails, `/usr/lib/systemd/system-generators/podman-system-generator --user --dryrun`
   run as `forgejo` prints the generator's errors.
8. Check both containers run (each is capped at 1 GB, so 2 GB for the pod):
   `$FJ podman pod stats --no-stream forgejo-pilot`
9. Open `http://127.0.0.1:3000` through an SSH tunnel or Tailscale Serve (tailnet only,
   no Funnel; confirm Hive is on the tailnet first), finish the install page, and create
   the admin account.
10. In the web UI, create the org `rusty-mill` and an empty repo `rusty_mill` (a normal
    repo, not a pull mirror: the bridge pushes `github/main` and `shadow/main` itself).

## C. Two runners, capped and isolated

Isolation choice (Nano, 2026-12-04): a dedicated user with rootless Podman, one fresh
container per job. See "Runner isolation" in the design note for the reasoning and the
trigger for moving to a VM.

11. Install the runner binary, verifying its signature (as root):
    `RUNNER_VERSION=13.2.0 && curl -fsSLo /tmp/forgejo-runner https://code.forgejo.org/forgejo/runner/releases/download/v${RUNNER_VERSION}/forgejo-runner-${RUNNER_VERSION}-linux-amd64 && curl -fsSLo /tmp/forgejo-runner.asc https://code.forgejo.org/forgejo/runner/releases/download/v${RUNNER_VERSION}/forgejo-runner-${RUNNER_VERSION}-linux-amd64.asc && gpg --keyserver hkps://keys.openpgp.org --recv EB114F5E6C0DC2BCDD183550A4B61A2DC5923710 && gpg --verify /tmp/forgejo-runner.asc /tmp/forgejo-runner && sudo install -m 0755 /tmp/forgejo-runner /usr/local/bin/forgejo-runner`
    (Use the newest 13.x release; 13.2 or later is needed for job summaries.)
12. Give `forgejo-ci` its own Podman socket:
    `sudo systemctl --user -M forgejo-ci@ enable --now podman.socket`
13. Write one config per runner as `forgejo-ci`:
    `sudo -u forgejo-ci -H sh -c 'cd && forgejo-runner generate-config > runner-1.yml && cp runner-1.yml runner-2.yml'`
    then set these in **both** files (`N` is 1 or 2):
    - `runner.capacity: 1` *(check)*: two runners, one job slot each
    - `runner.file: .runner-N` *(check)*: each keeps its own registration
    - `runner.labels: ["linux-pilot:docker://ghcr.io/catthehacker/ubuntu:act-24.04"]`
    - `container.docker_host: unix:///run/user/UID/podman/podman.sock`, with `UID` from `id -u forgejo-ci`
    - `container.privileged: false` *(check)*
    - `container.network: fp-jobs`, the network from step 14 *(check)*
    - `container.valid_volumes: ["/srv/forgejo-pilot/cache"]` so jobs mount nothing else *(check)*
    - `host.workdir_parent: /srv/forgejo-pilot/cache/work-N` *(check)*
14. Create the job network as `forgejo-ci`: `sudo -u forgejo-ci -H env XDG_RUNTIME_DIR=/run/user/$(id -u forgejo-ci) podman network create fp-jobs`.
    Rootless Podman jobs reach the internet through pasta but not `tailscale0`; confirm
    with `... podman run --rm --network fp-jobs docker.io/library/alpine wget -qO- -T 5 http://100.100.100.100` failing.
15. In Forgejo, Site Administration → Actions → Runners → Create new runner, twice. Paste
    each UUID and token into `server.connections.forgejo` in that runner's config file.
16. Start both as capped system services. Check `nproc` first: `CPUQuota=500%` each is about
    40% of 24 threads together; scale to 40% of whatever it prints.
    `for n in 1 2; do sudo systemd-run --unit forgejo-runner-$n --uid forgejo-ci -E XDG_RUNTIME_DIR=/run/user/$(id -u forgejo-ci) -p MemoryMax=10G -p CPUQuota=500% -p WorkingDirectory=/srv/forgejo-pilot/forgejo-ci forgejo-runner daemon -c /srv/forgejo-pilot/forgejo-ci/runner-$n.yml; done`
    These units are transient: after a reboot the runners stay off until this step is
    rerun, which is the safe default for a pilot. The Forgejo server comes back by itself.

## D. Bridge credential

17. On GitHub, create a fine-grained token for Rusty-Mill/rusty_mill with **read-only**
    Contents, Pull requests, Actions and Metadata, and nothing else. Store it for
    `forgejo-bridge` only:
    `sudo -u forgejo-bridge -H sh -c 'cd && umask 077 && cat > .github-token'` (paste, then Ctrl-D)
18. In Forgejo, create a `shadow-bridge` user with write access to `rusty-mill/rusty_mill`,
    make an access token for it, and store it the same way in `~forgejo-bridge/.forgejo-token`.

## Stop and rollback

- Stop now (a stop gate, or Nano needs the cores): `sudo systemctl stop forgejo-runner-1 forgejo-runner-2`
- Full rollback, nothing else on Hive is touched:
  ```bash
  sudo systemctl stop forgejo-runner-1 forgejo-runner-2
  sudo loginctl terminate-user forgejo forgejo-ci forgejo-bridge
  for u in forgejo forgejo-ci forgejo-bridge; do sudo userdel -r $u; done
  sudo rm -rf /usr/local/bin/forgejo-runner
  sudo umount /srv/forgejo-pilot && sudo lvremove -y fedora/pilot
  sudo sed -i '\#/srv/forgejo-pilot#d' /etc/fstab && sudo semanage fcontext -d /srv/forgejo-pilot
  tailscale serve reset   # only if nothing else on Hive uses Tailscale Serve
  ```
  `userdel -r` removes the Quadlet files, volumes, images and runner registrations with
  the users, `lvremove` returns the 400 GB to the volume group, and the subuid/subgid ranges are freed.
  Only the root growth stays. Then revoke the GitHub token from
  step 17.

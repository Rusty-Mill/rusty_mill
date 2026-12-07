# Forgejo pilot: setup on Hive (cards #1672, #1681)

Steps Nano runs on Hive (Fedora Server 45, bash). Each step is one paste. The design and
its limits are in [forgejo-pilot.md](forgejo-pilot.md); this page only installs them.
Nothing here touches GitHub except one read-only token (step 19). Hive is also the dev
host, so nothing below touches Nano's own user, home or sign-ins.

Steps 1 to 18 were run on Hive on 2026-12-04 and this page records what worked, including
the corrections that run needed. Steps 19 and 20 (the bridge credential) ran 2026-12-04.

**Section E: both prerequisites are merged, but each live action needs its own fresh approval from Nano.** Both prerequisites merged 2026-12-06: the
bridge with its provenance gate ([PR #2110](https://github.com/Rusty-Mill/rusty_mill/pull/2110))
and the report that accepts `excluded` records
([PR #2133](https://github.com/Rusty-Mill/rusty_mill/pull/2133)). Steps 21 to 25: fetch, trusted list,
non-publishing preflight, a hand-run live pass, and the timer last. An approval covers
only the action it named, once: it does not carry over to another live run or to the timer.

Hive's reserved LAN address is `192.168.10.174`; it appears in the base URL, so a DHCP
reservation is required. Hive is not on the tailnet, so Nano reaches the web UI over an
SSH tunnel.

Sources, read 2026-12-02 and 2026-12-04: [Forgejo Docker install (v15)](https://forgejo.org/docs/v15.0/admin/installation/docker/),
[Podman Quadlet](https://docs.podman.io/en/latest/markdown/podman-systemd.unit.5.html),
[runner binary install](https://forgejo.org/docs/latest/admin/actions/installation/binary/),
[runner registration (v15)](https://forgejo.org/docs/v15.0/admin/actions/registration/),
[runner configuration](https://forgejo.org/docs/latest/admin/actions/configuration/). The
runner's own `forgejo-runner generate-config` file documents every key and is the
authority where a page above is silent.

## A. Disk, users and directories

Hive's install left root at 15 GB (7.7 GB free on 2026-12-04) with 936 GB of the volume
group unallocated, which is too small for rootless images and Rust build output. This
step grows root for Nano's own dev use and gives the pilot its own volume, so the pilot
cannot fill Hive's root.

1. Grow root to 100 GB and create a 400 GB `pilot` volume mounted at `/srv/forgejo-pilot`
   (about 450 GB stays free in the volume group). Growing root cannot be undone (XFS does
   not shrink), but it only uses space that was idle:
```bash
command -v semanage >/dev/null || sudo dnf install -y policycoreutils-python-utils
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
   rootless Podman expects.
2. Create the three service users with their homes on the pilot volume, none with sudo or
   GitHub credentials, plus the cache directory:
   `for u in forgejo forgejo-ci forgejo-bridge; do sudo useradd --create-home --home-dir /srv/forgejo-pilot/$u $u; done && sudo mkdir -p /srv/forgejo-pilot/cache && sudo chown forgejo-ci: /srv/forgejo-pilot/cache && sudo restorecon -R /srv/forgejo-pilot`
3. Let the service users run user services without a login:
   `sudo loginctl enable-linger forgejo forgejo-ci forgejo-bridge`

## B. Forgejo 15 LTS and PostgreSQL as Quadlets

4. In this shell, define the helper that runs a command as `forgejo` (rerun in every new shell):
   `FJ="sudo -u forgejo -H env XDG_RUNTIME_DIR=/run/user/$(id -u forgejo)"`
5. Create the database password as a Podman secret, so it is in no file:
   `$FJ sh -c 'cd && openssl rand -hex 24 | podman secret create fp-db-pass -'`
6. Save the Quadlet files (one pod, two containers, two named volumes) in
   `/srv/forgejo-pilot/forgejo/.config/containers/systemd/`. Forgejo listens on loopback
   and on Hive's LAN address only, and its base URL is that address, because job
   containers must reach it for checkout (see the design note, "Credential boundary").
   Hive's firewall stays closed to the LAN, so nothing new is exposed:

```bash
HIVEIP=192.168.10.174
D=/srv/forgejo-pilot/forgejo/.config/containers/systemd
sudo -u forgejo mkdir -p $D
sudo -u forgejo tee $D/forgejo-pilot.pod >/dev/null <<EOF
[Pod]
PodName=forgejo-pilot
PublishPort=127.0.0.1:3000:3000
PublishPort=$HIVEIP:3000:3000
PublishPort=127.0.0.1:2222:2222
EOF
for v in fp-db-data fp-data; do printf '[Volume]\n' | sudo -u forgejo tee $D/$v.volume >/dev/null; done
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
sudo -u forgejo tee $D/fp-forgejo.container >/dev/null <<EOF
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
Environment=FORGEJO__server__ROOT_URL=http://$HIVEIP:3000/
Environment=FORGEJO__server__DOMAIN=$HIVEIP
Secret=fp-db-pass,type=env,target=FORGEJO__database__PASSWD
Volume=fp-data.volume:/var/lib/gitea
PodmanArgs=--memory=1g

[Service]
Restart=on-failure
TimeoutStartSec=900

[Install]
WantedBy=default.target
EOF
```

   Named volumes avoid the bind-mount ownership problem rootless images hit; they live in
   `~forgejo`, which is the "own data volume" and is gone with the user. The installer
   saves Forgejo's config under `/var/lib/gitea/custom/conf/app.ini`, inside that volume.
7. Start them. Quadlet also enables them, so the server comes back after a reboot:
   `sudo systemctl --user -M forgejo@ daemon-reload && sudo systemctl --user -M forgejo@ start fp-forgejo.service`
   If a unit fails, `/usr/lib/systemd/system-generators/podman-system-generator --user --dryrun`
   run as `forgejo` prints the generator's errors.
8. Check both containers run (each is capped at 1 GB, so 2 GB for the pod) and that the
   web server answers (`200`):
   `$FJ sh -c 'cd; podman pod stats --no-stream forgejo-pilot'; curl -s -o /dev/null -w '%{http_code}\n' http://127.0.0.1:3000/`
9. From Nano's PC, open an SSH tunnel and browse to `http://127.0.0.1:3000`. In PowerShell:
   `ssh -N -L 3000:127.0.0.1:3000 baileyrd@hive`
   On the install page leave the database fields as prefilled, keep self-registration
   disabled, open "Administrator account settings" and create the admin account before
   clicking Install. Quirk: Forgejo builds links from its base URL, which is Hive's LAN
   address and is closed to the PC, so a click can land on a timeout page. Replace
   `192.168.10.174` in the address bar with `127.0.0.1`, or allow port 3000 from the PC's
   address only in firewalld if that gets tedious.
10. In the web UI, create the org `rusty-mill` (private) and an empty private repo
    `rusty_mill` under it: no README, .gitignore or license, default branch `main`, object
    format sha1 to match GitHub. A normal repo, not a pull mirror: the bridge pushes
    `github/main` and `shadow/main` itself.

## C. Network guard and two runners

Isolation choice (Nano, 2026-12-04): a dedicated user with rootless Podman, one fresh
container per job. See "Runner isolation" in the design note for the reasoning and the
trigger for moving to a VM.

11. Guard the runners' network. This does three things: it drops `forgejo-ci`'s traffic to
    loopback and private ranges (the LAN and anything on `tailscale0`) except Forgejo on
    port 3000, it makes the rule permanent, and it gives job containers an address of their
    own. Without that last part `pasta` copies Hive's LAN address into each container, so a
    job's connection to Forgejo at that address goes nowhere. IPv4 only, so the IPv4 rules
    cover everything:

```bash
HIVEIP=192.168.10.174
CIUID=$(id -u forgejo-ci)
sudo mkdir -p /etc/nftables
sudo tee /etc/nftables/fp-guard.nft >/dev/null <<EOF
table inet fp_guard
delete table inet fp_guard
table inet fp_guard {
  chain output {
    type filter hook output priority 0; policy accept;
    meta skuid $CIUID ip daddr $HIVEIP tcp dport 3000 accept
    meta skuid $CIUID ip daddr 127.0.0.53 accept
    meta skuid $CIUID ip daddr { 127.0.0.0/8, 10.0.0.0/8, 172.16.0.0/12, 192.168.0.0/16, 100.64.0.0/10, 169.254.0.0/16 } drop
    meta skuid $CIUID ip6 daddr { ::1, fc00::/7, fe80::/10 } drop
  }
}
EOF
sudo tee /etc/systemd/system/fp-guard.service >/dev/null <<'EOF'
[Unit]
Description=Keep forgejo-ci jobs off the LAN and loopback
[Service]
Type=oneshot
RemainAfterExit=yes
ExecStart=/usr/sbin/nft -f /etc/nftables/fp-guard.nft
ExecStop=/usr/sbin/nft delete table inet fp_guard
[Install]
WantedBy=multi-user.target
EOF
sudo systemctl daemon-reload && sudo systemctl enable --now fp-guard.service
sudo -u forgejo-ci mkdir -p /srv/forgejo-pilot/forgejo-ci/.config/containers
printf '[network]\npasta_options = ["-4", "--address", "10.77.0.2", "--netmask", "255.255.255.0", "--gateway", "10.77.0.1"]\n' | sudo -u forgejo-ci tee /srv/forgejo-pilot/forgejo-ci/.config/containers/containers.conf >/dev/null
```

    `127.0.0.53` is the local DNS stub; it must stay reachable or jobs cannot resolve names.
    The home router's address and the `10.77.0.x` job addresses are specific to Hive's
    network; adjust them if the LAN uses other ranges.
12. Check the guard in the mode the runner uses (a per-job bridge network). Expected: Forgejo
    and `example.com` print only `done`; the router (change `192.168.10.1` to the LAN's
    gateway) shows a timeout:
```bash
CI="sudo -u forgejo-ci -H env XDG_RUNTIME_DIR=/run/user/$(id -u forgejo-ci)"
$CI sh -c 'cd; podman network create fp-test >/dev/null'
for u in http://192.168.10.174:3000/ http://192.168.10.1 https://example.com; do
  printf '%s -> ' $u
  $CI sh -c "cd; podman run --rm --network fp-test docker.io/library/alpine sh -c 'wget -q -O /dev/null -T 5 $u 2>&1 | tail -1; echo done'" | tr '\n' ' '; echo
done
$CI sh -c 'cd; podman network rm fp-test >/dev/null'
```
13. Install the runner binary, verifying its signature (as root):
    `RUNNER_VERSION=13.2.0 && curl -fsSLo /tmp/forgejo-runner https://code.forgejo.org/forgejo/runner/releases/download/v${RUNNER_VERSION}/forgejo-runner-${RUNNER_VERSION}-linux-amd64 && curl -fsSLo /tmp/forgejo-runner.asc https://code.forgejo.org/forgejo/runner/releases/download/v${RUNNER_VERSION}/forgejo-runner-${RUNNER_VERSION}-linux-amd64.asc && gpg --keyserver hkps://keys.openpgp.org --recv EB114F5E6C0DC2BCDD183550A4B61A2DC5923710 && gpg --verify /tmp/forgejo-runner.asc /tmp/forgejo-runner && sudo install -m 0755 /tmp/forgejo-runner /usr/local/bin/forgejo-runner`
    The verify must say "Good signature" with primary fingerprint `EB11 4F5E 6C0D C2BC DD18
    3550 A4B6 1A2D C592 3710`; the "not certified" warning is normal on a fresh keyring.
    (Use the newest 13.x release; 13.2 or later is needed for job summaries.)
14. Give `forgejo-ci` its own Podman socket:
    `sudo systemctl --user -M forgejo-ci@ enable --now podman.socket`
15. Write one config per runner as `forgejo-ci`, then give each its own registration file,
    job label and cache directory (two runners sharing one cache database makes the second
    one's cache server fail):
```bash
sudo -u forgejo-ci -H sh -c 'cd && forgejo-runner generate-config > runner-1.yml && cp runner-1.yml runner-2.yml'
for n in 1 2; do
  sudo -u forgejo-ci mkdir -p /srv/forgejo-pilot/cache/runner-$n
  sudo -u forgejo-ci sed -i -e "s|^  file: .runner\$|  file: .runner-$n|" -e 's|^  labels: \[\]$|  labels: ["linux-pilot:docker://ghcr.io/catthehacker/ubuntu:act-24.04"]|' -e "79,140s|^  dir: \"\"\$|  dir: /srv/forgejo-pilot/cache/runner-$n|" /srv/forgejo-pilot/forgejo-ci/runner-$n.yml
done
```
    Leave these at their generated defaults, on purpose: `runner.capacity: 1` (two runners,
    one slot each), `container.privileged: false`, `container.network: ""` (a fresh network
    per job), `container.valid_volumes: []` (jobs mount no host paths) and
    `container.docker_host: "-"`. **Never set `container.docker_host` to the Podman
    socket:** that key mounts the socket into every job container. The runner finds the
    daemon through `DOCKER_HOST` in its own unit (step 17).
16. In Forgejo, Site Administration → Actions → Runners → Create new runner, twice, named
    `hive-1` and `hive-2`. Each shows a UUID and a token once. Register each with this
    function (run `reg 1`, then `reg 2`, one at a time). It keeps the token out of the
    config and out of shell history:
```bash
reg() {
  n=$1; f=/srv/forgejo-pilot/forgejo-ci
  read -rp "runner $n UUID: " uuid; read -rsp "runner $n token: " tok; echo
  printf '%s' "$tok" | sudo -u forgejo-ci sh -c "umask 077; cat > $f/runner-$n.token"
  printf '    forgejo:\n      url: http://192.168.10.174:3000/\n      uuid: %s\n      token_url: file:%s/runner-%s.token\n' "$uuid" "$f" "$n" | sudo -u forgejo-ci tee -a $f/runner-$n.yml >/dev/null
  sudo tail -5 $f/runner-$n.yml
}
```
17. Start both as capped system services. `CPUQuota=500%` each is about 40% of Hive's 24
    threads together:
```bash
CIUID=$(id -u forgejo-ci)
for n in 1 2; do
  sudo systemd-run --unit forgejo-runner-$n --uid forgejo-ci \
    -E XDG_RUNTIME_DIR=/run/user/$CIUID -E DOCKER_HOST=unix:///run/user/$CIUID/podman/podman.sock \
    -p MemoryMax=10G -p CPUQuota=500% -p WorkingDirectory=/srv/forgejo-pilot/forgejo-ci \
    forgejo-runner daemon -c /srv/forgejo-pilot/forgejo-ci/runner-$n.yml
done
```
    These units are transient: after a reboot the runners stay off until this step is
    rerun, which is the safe default for a pilot. The Forgejo server and the guard come
    back by themselves.
18. Check: both units `active`, and each logs "declared successfully" with the
    `linux-pilot` label; the Runners page shows both idle:
    `sudo systemctl is-active forgejo-runner-1 forgejo-runner-2; sudo journalctl -u forgejo-runner-1 -u forgejo-runner-2 -n 20 --no-pager`
    Smoke test (2026-12-04): a throwaway private repo `rusty-mill/smoke` with a one-step
    workflow (`runs-on: linux-pilot`, `actions/checkout@v4`, then `id`, a curl to the
    router, a curl to `https://example.com`, and a look for `/var/run/docker.sock`) ran
    green in 22 s on `hive-2`: checkout from Forgejo worked, the router showed `000`
    (blocked), the internet `200`, and the job had no Docker socket. The first run spent 15 s
    pulling the job image.
    The runner caches are per-runner; a runner's cache server listens on a random port that
    the guard keeps jobs away from, so `actions/cache` will not work from a job until the
    workflow port decides between opening a fixed port and a local `sccache`.

## D. Bridge credential

Both credentials belong to `forgejo-bridge` only and are never shown on screen. Forgejo's
CLI runs as `forgejo`, which cannot enter Nano's home, so every call is wrapped in
`sh -c 'cd; ...'`. Ran 2026-12-04.

19. On GitHub, create a fine-grained token for Rusty-Mill/rusty_mill only, 30-day expiry,
    **read-only** Contents, Pull requests, Actions and Metadata, and nothing else. Store it
    and check it (expect `github: 200`):
    ```bash
    sudo -u forgejo-bridge -H sh -c 'cd && umask 077 && cat > .github-token'   # paste, then Ctrl-D
    sudo -u forgejo-bridge -H sh -c 'cd && { printf "header = \"Authorization: Bearer "; tr -d "\n" < .github-token; printf "\"\n"; } | curl -s -K - -o /dev/null -w "github: %{http_code}\n" https://api.github.com/repos/Rusty-Mill/rusty_mill'
    ```
20. Create the `shadow-bridge` Forgejo user from the CLI, add it in the web UI as a
    collaborator with write access on `rusty-mill/rusty_mill` (repo Settings, Collaborators),
    then pipe a `write:repository` token straight into the bridge user's file:
    ```bash
    FJ="sudo -u forgejo -H env XDG_RUNTIME_DIR=/run/user/$(id -u forgejo)"
    $FJ sh -c 'cd; podman exec -u git fp-forgejo forgejo admin user create --username shadow-bridge --email shadow-bridge@hive.invalid --random-password --must-change-password=false'
    $FJ sh -c 'cd; podman exec -u git fp-forgejo forgejo admin user generate-access-token --username shadow-bridge --token-name bridge --scopes write:repository --raw' | sudo -u forgejo-bridge -H sh -c 'cd && umask 077 && cat > .forgejo-token'
    sudo -u forgejo-bridge -H sh -c 'cd && { printf "header = \"Authorization: token "; tr -d "\n" < .forgejo-token; printf "\"\n"; } | curl -s -K - -w "\nforgejo: %{http_code}\n" http://127.0.0.1:3000/api/v1/repos/rusty-mill/rusty_mill | rg -o "\"push\":[a-z]+|forgejo: [0-9]+"'
    ```
    Expect `"push":true` and `forgejo: 200`. `/api/v1/user` answers 403 on purpose: the
    token has no user scope.

## E. Bridge install

Run as `baileyrd` over SSH on Hive (bash). The bridge is one stdlib Python file; it needs
`python3` and `git`. It is pinned to a merge commit, so a later change to `main` never
changes what runs on Hive.

21. Fetch the script with the bridge's read-only token, pinned to #2110's merge commit:
    ```bash
    sudo -u forgejo-bridge -H sh -c 'cd && { printf "header = \"Authorization: Bearer "; tr -d "\n" < .github-token; printf "\"\n"; } | curl -fsS -K - -H "Accept: application/vnd.github.raw" "https://api.github.com/repos/Rusty-Mill/rusty_mill/contents/.github/scripts/forgejo_pilot_bridge.py?ref=036b0fb2d5eb845b33bdce0cd99020e374f3bf34" -o bridge.py && python3 -I -c "import ast,sys;ast.parse(open(\"bridge.py\").read())" && wc -l bridge.py'
    ```
22. Write the trusted-author list, one GitHub login per line, outside the repository. Start
    with humans only. An agent that is not listed is excluded as `author` and recorded
    with its login, which is how you learn the exact login to add:
    ```bash
    sudo -u forgejo-bridge -H sh -c 'cd && umask 077 && printf "%s\n" baileyrd dottiusmaximus > trusted-authors.txt && cat trusted-authors.txt'
    ```
23. Preflight. It reads files and parses arguments only: no network, no push, no state
    written. It checks that the script parses and shows its options, that both token files
    exist with mode 600 and that the trusted list is not empty:
    ```bash
    sudo -u forgejo-bridge -H sh -c 'cd && python3 -I bridge.py --help >/dev/null && echo "script: ok" && stat -c "%a %n" .github-token .forgejo-token && rg -c . trusted-authors.txt'
    ```
    Expect `script: ok`, `600` on both token files and a count of at least 1.
24. **Live pass. Run it only after Nano's explicit approval for this run; an earlier approval
    does not cover it.** `--once` has no dry-run mode. It
    always pushes the mirrored `github/main` and `shadow/main` to Forgejo, and if a trusted
    entry is in the merge queue it also pushes that PR's head, opens a Forgejo PR and
    records the attempt. Run it by hand, in the foreground (the first pass clones `main`,
    so allow minutes). Nothing runs on a timer yet:
    ```bash
    sudo -u forgejo-bridge -H sh -c 'cd && python3 -I bridge.py --once'
    sudo -u forgejo-bridge -H sh -c 'cd && cat mirror.git/synced-main; ls -l attempts.jsonl attempts.jsonl.observed 2>&1'
    ```
    Expect `copied N enqueue(s)`. With an empty queue `N` is 0 and no attempt file exists:
    that is correct. The mirror's own branch list shows only `main`; `github/main` and
    `shadow/main` live in Forgejo, so check them there, and both should sit at the SHA in
    `synced-main`. Then set the Forgejo default branch to `shadow/main` (repo Settings,
    Branches). Ran 2026-12-06 with an empty queue under Nano's approval for that one pass: `copied 0`,
    both branches pushed. Any further run, with a PR queued or not, needs a new approval.
25. **Timer. Install it only with Nano's separate, explicit approval for the timer**, after a
    step 24 pass behaved; approving a live pass does not approve the timer. A one-minute
    poll keeps arrival times close to GitHub's:
```bash
sudo tee /etc/systemd/system/forgejo-pilot-bridge.service >/dev/null <<'EOF'
[Unit]
Description=Forgejo pilot bridge, one pass
After=network-online.target

[Service]
Type=oneshot
User=forgejo-bridge
WorkingDirectory=/srv/forgejo-pilot/forgejo-bridge
ExecStart=/usr/bin/python3 -I /srv/forgejo-pilot/forgejo-bridge/bridge.py --once
TimeoutStartSec=900
NoNewPrivileges=true
ProtectSystem=strict
ReadWritePaths=/srv/forgejo-pilot/forgejo-bridge
PrivateTmp=true
EOF
sudo tee /etc/systemd/system/forgejo-pilot-bridge.timer >/dev/null <<'EOF'
[Unit]
Description=Poll the GitHub merge queue

[Timer]
OnBootSec=60
OnUnitActiveSec=60
AccuracySec=5s

[Install]
WantedBy=timers.target
EOF
sudo systemctl daemon-reload && sudo systemctl enable --now forgejo-pilot-bridge.timer
systemctl list-timers forgejo-pilot-bridge.timer --no-pager
```
    Watch one pass: `journalctl -u forgejo-pilot-bridge.service -n 20 --no-pager`. A failed
    pass is retried on the next tick and writes no record.

Not covered: the bridge copies enqueues and records exclusions. It does not enqueue on the
shadow queue or record outcomes yet; both wait for the queue-service check.

## Stop and rollback

- Stop now (a stop gate, or Nano needs the cores): `sudo systemctl stop forgejo-runner-1 forgejo-runner-2`
- Full rollback, nothing else on Hive is touched:
  ```bash
  sudo systemctl stop forgejo-runner-1 forgejo-runner-2
  sudo systemctl disable --now fp-guard.service
  sudo rm -f /etc/systemd/system/fp-guard.service /etc/nftables/fp-guard.nft /usr/local/bin/forgejo-runner
  sudo loginctl terminate-user forgejo forgejo-ci forgejo-bridge
  for u in forgejo forgejo-ci forgejo-bridge; do sudo userdel -r $u; done
  sudo umount /srv/forgejo-pilot && sudo lvremove -y fedora/pilot
  sudo sed -i '\#/srv/forgejo-pilot#d' /etc/fstab && sudo semanage fcontext -d /srv/forgejo-pilot
  ```
  `userdel -r` removes the Quadlet files, volumes, images and runner registrations with
  the users, `lvremove` returns the 400 GB to the volume group, and the subuid/subgid
  ranges are freed. Only the root growth stays. Then delete the two runners in the Forgejo
  UI (they go with the volume anyway) and revoke the GitHub token from step 19.

To stop the bridge: `sudo systemctl disable --now forgejo-pilot-bridge.timer`. Its state files stay in `/srv/forgejo-pilot/forgejo-bridge` for the record.

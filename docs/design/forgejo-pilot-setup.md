# Forgejo pilot: setup on BaileyAi (card #1672)

Steps Nano runs on BaileyAi (Fedora, bash). Each step is one action. The design and its
limits are in [forgejo-pilot.md](forgejo-pilot.md); this page only installs them. Nothing
here touches GitHub except one read-only token (step 12).

Sources, read 2026-12-02: [Forgejo Docker install (v15)](https://forgejo.org/docs/v15.0/admin/installation/docker/),
[runner binary install](https://forgejo.org/docs/latest/admin/actions/installation/binary/),
[runner registration (v15)](https://forgejo.org/docs/v15.0/admin/actions/registration/),
[runner configuration](https://forgejo.org/docs/latest/admin/actions/configuration/).
Key names marked *(check)* were not on those pages; confirm them in the config file that
`forgejo-runner generate-config` writes, which documents every key.

## A. Users and directories

1. Create the three service users, none with sudo or GitHub credentials:
   `sudo useradd --create-home forgejo && sudo useradd --create-home forgejo-ci && sudo useradd --create-home forgejo-bridge`
2. Create the pilot directory, one place to delete on rollback:
   `sudo mkdir -p /srv/forgejo-pilot/{forgejo,db,cache} && sudo chown forgejo: /srv/forgejo-pilot/{forgejo,db} && sudo chown forgejo-ci: /srv/forgejo-pilot/cache`
3. Let the service users run user services without a login:
   `sudo loginctl enable-linger forgejo forgejo-ci forgejo-bridge`

## B. Forgejo 15 LTS and PostgreSQL

4. As `forgejo`, create the pod, listening on localhost only:
   `sudo -iu forgejo podman pod create --name forgejo-pilot -p 127.0.0.1:3000:3000 -p 127.0.0.1:2222:2222`
5. Start PostgreSQL in the pod (pick a password; it stays on this host):
   `sudo -iu forgejo podman run -d --pod forgejo-pilot --name fp-db --memory 1g -e POSTGRES_USER=forgejo -e POSTGRES_PASSWORD=CHANGE_ME -e POSTGRES_DB=forgejo -v /srv/forgejo-pilot/db:/var/lib/postgresql/data:Z docker.io/library/postgres:16`
6. Start Forgejo 15 (rootless image) in the pod:
   `sudo -iu forgejo podman run -d --pod forgejo-pilot --name fp-forgejo --memory 1g -e FORGEJO__database__DB_TYPE=postgres -e FORGEJO__database__HOST=127.0.0.1:5432 -e FORGEJO__database__NAME=forgejo -e FORGEJO__database__USER=forgejo -e FORGEJO__database__PASSWD=CHANGE_ME -e FORGEJO__security__REVERSE_PROXY_TRUSTED_PROXIES=127.0.0.0/8,::1/128 -v /srv/forgejo-pilot/forgejo:/var/lib/gitea:Z codeberg.org/forgejo/forgejo:15-rootless`
7. Check both containers run (each is capped at 1 GB, 2 GB for the pod):
   `sudo -iu forgejo podman pod stats --no-stream forgejo-pilot`
8. Open `http://127.0.0.1:3000` through an SSH tunnel or Tailscale Serve (tailnet only,
   no Funnel), finish the install page, and create the admin account.
9. In the web UI, create the org `rusty-mill` and an empty repo `rusty_mill` (a normal
   repo, not a pull mirror: the bridge pushes `github/main` and `shadow/main` itself).

## C. Runner, capped and isolated

10. Install the runner binary, verifying its signature (as root):
    `RUNNER_VERSION=13.2.0 && curl -fsSLo /tmp/forgejo-runner https://code.forgejo.org/forgejo/runner/releases/download/v${RUNNER_VERSION}/forgejo-runner-${RUNNER_VERSION}-linux-amd64 && curl -fsSLo /tmp/forgejo-runner.asc https://code.forgejo.org/forgejo/runner/releases/download/v${RUNNER_VERSION}/forgejo-runner-${RUNNER_VERSION}-linux-amd64.asc && gpg --keyserver hkps://keys.openpgp.org --recv EB114F5E6C0DC2BCDD183550A4B61A2DC5923710 && gpg --verify /tmp/forgejo-runner.asc /tmp/forgejo-runner && sudo install -m 0755 /tmp/forgejo-runner /usr/local/bin/forgejo-runner`
    (Use the newest 13.x release; 13.2 or later is needed for job summaries.)
11. Give `forgejo-ci` its own Podman socket:
    `sudo systemctl --user -M forgejo-ci@ enable --now podman.socket`
12. Write the runner config as `forgejo-ci`:
    `sudo -iu forgejo-ci sh -c 'forgejo-runner generate-config > ~/runner-config.yml'`
    then set, in that file:
    - `runner.capacity: 2` *(check)*
    - `runner.labels: ["linux-pilot:docker://ghcr.io/catthehacker/ubuntu:act-24.04"]`
    - `container.docker_host: unix:///run/user/$(id -u forgejo-ci)/podman/podman.sock`
    - `container.privileged: false` *(check)*
    - `container.network:` a Podman network with no tailnet route (step 14) *(check)*
    - `container.valid_volumes: ["/srv/forgejo-pilot/cache"]` so jobs mount nothing else *(check)*
13. In Forgejo, Site Administration → Actions → Runners → Create new runner. Paste the
    shown UUID and token into `server.connections.forgejo` in `runner-config.yml`.
14. Create the job network as `forgejo-ci`: `sudo -iu forgejo-ci podman network create fp-jobs`.
    Rootless Podman jobs reach the internet through slirp/pasta but not `tailscale0`;
    confirm with `sudo -iu forgejo-ci podman run --rm --network fp-jobs docker.io/library/alpine wget -qO- -T 5 http://100.100.100.100` failing.
15. Install the runner as a capped system service:
    `sudo systemd-run --unit forgejo-runner --uid forgejo-ci -E XDG_RUNTIME_DIR=/run/user/$(id -u forgejo-ci) -p MemoryMax=12G -p CPUQuota=800% -p WorkingDirectory=/home/forgejo-ci forgejo-runner daemon -c /home/forgejo-ci/runner-config.yml`
    Check `nproc`: `CPUQuota=800%` is half of 16 cores; use half of whatever it prints.
    This unit is transient: after a reboot the runner stays off until this step is rerun,
    which is the safe default for a pilot.

## D. Bridge credential

16. On GitHub, create a fine-grained token for Rusty-Mill/rusty_mill with **read-only**
    Contents, Pull requests, Actions and Metadata, and nothing else. Store it for
    `forgejo-bridge` only:
    `sudo -iu forgejo-bridge sh -c 'umask 077 && cat > ~/.github-token'` (paste, then Ctrl-D)
17. In Forgejo, create a `shadow-bridge` user with write access to `rusty-mill/rusty_mill`,
    make an access token for it, and store it the same way in `~forgejo-bridge/.forgejo-token`.

## Stop and rollback

- Stop now (benchmark run, a stop gate): `sudo systemctl stop forgejo-runner`
- Full rollback: `sudo systemctl stop forgejo-runner; sudo -iu forgejo podman pod rm -f forgejo-pilot; sudo rm -rf /srv/forgejo-pilot`,
  then delete the runner in the Forgejo UI (gone with the pod) and revoke the GitHub token
  from step 16.

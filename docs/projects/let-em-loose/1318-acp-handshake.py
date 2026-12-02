#!/usr/bin/python3 -I
"""#1318 toy run, step 3: a no-cost check that `claude-code-acp` starts under
`lel-jail` with the builder's read and write roots and answers `initialize`
and `session/new`. It never sends `session/prompt`, so no model is asked.

Run inside a delegated user scope (1318-toy-run.sh does it):
  systemd-run --user --scope -p Delegate=yes python3 -I 1318-acp-handshake.py \
      LEL_JAIL WORKDIR [READ_ROOT]...
First, in the same jail, it checks that the API's host resolves
(`lel:1318:jail-reads-resolver-config`; a lookup, no request). It makes a child
cgroup below its own with orch's 16 GiB `memory.max` (D274), a
scratch worktree in WORKDIR and a jail.json shaped like orch's (`builder/live.rs`
`jail_file`). It passes only if the agent is still up, with no abort on stderr,
5 s after `session/new`. Then it kills the
jail and removes its cgroup and the Claude config dir with whatever the CLI
wrote in it (D251: no login or session state is kept). Exit 0 and "handshake ok" on success.
"""
import json
import os
import select
import shutil
import socket
import subprocess
import sys
import time

WAIT = 120  # seconds for each answer
SYSTEM = ["/usr", "/bin", "/lib", "/lib64", "/etc"]


def own_cgroup() -> str:
    line = open("/proc/self/cgroup").read().strip()
    return "/sys/fs/cgroup" + line.split("::", 1)[1]


MEMORY_MAX = 16 << 30  # the builder's real memory cap, its cgroup's memory.max (D274)
ADDRESS_SPACE = 1 << 40  # RLIMIT_AS backstop only: V8 reserves far more than it uses (D274)
API_HOST = "api.anthropic.com"  # the host the Claude CLI calls; only looked up, never contacted
CLEAN_WAIT = 5  # seconds the agent must stay up, quiet, after session/new
MEMFIX = ("as root, write /etc/systemd/system/user@.service.d/delegate.conf with [Service] and "
          "Delegate=cpu cpuset io memory pids, run systemctl daemon-reload, then log out and in")


def delegate_memory(own: str) -> None:
    """Let `own`'s children be capped like orch caps a builder (`builder/live.rs`
    `cap_memory`, D274). This process moves to a leaf first: a cgroup with processes
    can't hand controllers to its children."""
    if "memory" not in open(os.path.join(own, "cgroup.controllers")).read().split():
        raise SystemExit(f"STOP: the user manager does not delegate the memory controller: {MEMFIX}")
    leaf = os.path.join(own, "self")
    os.mkdir(leaf)
    with open(os.path.join(leaf, "cgroup.procs"), "w") as f:
        f.write(str(os.getpid()))
    with open(os.path.join(own, "cgroup.subtree_control"), "w") as f:
        f.write("+memory")


def capped_cgroup(own: str, name: str) -> str:
    """A child of `own` for one jail, with the builder's `memory.max`."""
    cgroup = os.path.join(own, name)
    os.mkdir(cgroup)
    with open(os.path.join(cgroup, "memory.max"), "w") as f:
        f.write(str(MEMORY_MAX))
    return cgroup


def remove_cgroup(cgroup: str) -> None:
    for _ in range(50):
        try:
            os.rmdir(cgroup)
            return
        except OSError:
            time.sleep(0.1)


def resolver_root(read: list) -> list:
    """The resolver config's directory when no read root covers its real path, as
    orch adds it (`builder/live.rs` `resolver_root`,
    `lel:1318:jail-reads-resolver-config`). On Fedora it is
    /run/systemd/resolve; without it the CLI can't resolve the API
    (EAI_AGAIN)."""
    if not os.path.exists("/etc/resolv.conf"):
        return []
    real = os.path.realpath("/etc/resolv.conf")
    if any(real == r or real.startswith(r.rstrip("/") + "/") for r in read):
        return []
    return [os.path.dirname(real)]


def dns_check(jail: str, work: str, own: str, wt: str, cfg: str, extra: list) -> None:
    """`lel:1318:jail-reads-resolver-config`: inside the builder's jail, resolve the
    API's host with node's `dns.lookup` (getaddrinfo, as the CLI does). No
    request is sent, so it is free."""
    status, spec_path, err_path = (os.path.join(work, n) for n in ("dns-status", "dns.json", "dns-stderr"))
    open(status, "w").close()
    cgroup = capped_cgroup(own, "dns-check")
    lookup = (f"require('dns').lookup('{API_HOST}',(e,a)=>"
              "{console.error(e?'lookup failed: '+e.code:'resolved: '+a);process.exit(e?1:0)})")
    spec = jail_spec(cgroup, status, wt, cfg, extra)
    spec["args"] = ["-c", f'exec node -e "{lookup}"']
    with open(spec_path, "w") as f:
        json.dump(spec, f)
    null = os.open(os.devnull, os.O_RDONLY)

    def fds() -> None:
        os.dup2(null, 3)
        os.dup2(null, 4)

    try:
        with open(err_path, "wb") as err_file:
            code = subprocess.call([jail, spec_path], preexec_fn=fds, pass_fds=(3, 4),
                                   stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                                   stderr=err_file, timeout=60)
    finally:
        os.close(null)
        with open(os.path.join(cgroup, "cgroup.kill"), "w") as f:
            f.write("1")
        remove_cgroup(cgroup)
    err = open(err_path, "rb").read().decode(errors="replace").strip()
    print("dns:", err[-500:] or "(no output)")
    if code != 0:
        raise SystemExit(f"STOP: {API_HOST} does not resolve inside the jail (exit {code})")


def claude_config(work: str) -> str:
    """The session's own CLAUDE_CONFIG_DIR, as orch makes it (`builder/live.rs`
    `claude_config`): one symlink to the read-only login, nothing copied."""
    login = os.path.join(os.environ["HOME"], ".claude", ".credentials.json")
    if not os.path.isfile(login):
        raise SystemExit(f"STOP: {login}: no Claude login to read (log in with `claude` first)")
    cfg = os.path.join(work, "claude")
    os.mkdir(cfg, 0o700)
    os.symlink(login, os.path.join(cfg, ".credentials.json"))
    return cfg


def jail_spec(cgroup: str, status: str, wt: str, cfg: str, extra: list) -> dict:
    home = os.environ["HOME"]
    read = [p for p in SYSTEM if os.path.exists(p)] + [os.path.join(home, ".claude")] + extra
    read += resolver_root(read)
    env = {k: os.environ[k] for k in ("PATH", "HOME", "LANG", "TERM") if k in os.environ}
    env["CLAUDE_CONFIG_DIR"] = cfg
    return {
        "cgroup": cgroup, "status": status, "cwd": wt, "read": read, "write": [wt, cfg],
        "limits": {"cpu_secs": 600, "memory_bytes": ADDRESS_SPACE, "file_bytes": 4 << 30,
                   "open_files": 4096, "processes": 512},
        "env": env, "token": None, "program": "/bin/sh",
        "args": ["-c", "exec claude-code-acp <&4 >&4 4>&-"],
    }


def answer(sock: socket.socket, want: int, buf: bytearray) -> dict:
    """The response with id `want`; other lines (notifications) are skipped."""
    until = time.monotonic() + WAIT
    while True:
        while b"\n" in buf:
            line, _, rest = bytes(buf).partition(b"\n")
            buf[:] = rest
            msg = json.loads(line)
            if msg.get("id") == want and "method" not in msg:
                return msg
        left = until - time.monotonic()
        if left <= 0 or not select.select([sock], [], [], left)[0]:
            raise SystemExit(f"STOP: no answer to request {want} within {WAIT}s")
        chunk = sock.recv(65536)
        if not chunk:
            raise SystemExit(f"STOP: the agent closed the socket before answering request {want}")
        buf.extend(chunk)


def call(sock: socket.socket, mid: int, method: str, params: dict, buf: bytearray) -> dict:
    sock.sendall((json.dumps({"jsonrpc": "2.0", "id": mid, "method": method, "params": params}) + "\n").encode())
    msg = answer(sock, mid, buf)
    if "error" in msg:
        raise SystemExit(f"STOP: {method} failed: {json.dumps(msg['error'])}")
    return msg["result"]


def main() -> None:
    jail, work, extra = sys.argv[1], sys.argv[2], sys.argv[3:]
    wt, status, spec_path, err_path = (os.path.join(work, n) for n in ("wt", "status", "jail.json", "stderr"))
    os.makedirs(wt, exist_ok=True)
    own = own_cgroup()
    delegate_memory(own)
    cfg = claude_config(work)
    try:
        dns_check(jail, work, own, wt, cfg, extra)
    except BaseException:
        shutil.rmtree(cfg, ignore_errors=True)
        raise
    cgroup = capped_cgroup(own, "acp-check")
    open(status, "w").close()
    with open(spec_path, "w") as f:
        json.dump(jail_spec(cgroup, status, wt, cfg, extra), f)
    ours, theirs = socket.socketpair()
    # High copies first, so placing them at 3 and 4 can't clobber either.
    slot = os.dup2(os.open(os.devnull, os.O_RDONLY), 40)  # stands in for the slot lock
    acp = os.dup2(theirs.fileno(), 41)

    def fds() -> None:
        os.dup2(slot, 3)
        os.dup2(acp, 4)

    # stderr goes to a file, not a pipe, so a chatty jail can't block on a full pipe.
    err_file = open(err_path, "wb")
    proc = subprocess.Popen([jail, spec_path], preexec_fn=fds, pass_fds=(3, 4),
                            stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                            stderr=err_file)
    err_file.close()
    theirs.close()
    os.close(acp)
    try:
        buf = bytearray()
        init = call(ours, 1, "initialize", {"protocolVersion": 1, "clientCapabilities": {
            "fs": {"readTextFile": False, "writeTextFile": False}, "terminal": False}}, buf)
        print("initialize:", json.dumps(init)[:400])
        new = call(ours, 2, "session/new", {"cwd": wt, "mcpServers": []}, buf)
        if not new.get("sessionId"):
            raise SystemExit("STOP: session/new answered no sessionId")
        print("session/new: sessionId", new["sessionId"])
        # A clean pass: the agent is still up and its stderr has no abort (the 2026-11-30
        # pass answered both calls, then V8 aborted on wasm in the background).
        time.sleep(CLEAN_WAIT)
        if proc.poll() is not None:
            raise SystemExit(f"STOP: the agent exited ({proc.returncode}) after session/new")
        with open(err_path, "rb") as f:
            err = f.read().decode(errors="replace")
        for bad in ("Aborted(", "Out of memory"):
            if bad in err:
                raise SystemExit(f"STOP: the agent's stderr shows {bad!r} after session/new")
        print("handshake ok")
    finally:
        with open(os.path.join(cgroup, "cgroup.kill"), "w") as f:
            f.write("1")
        proc.wait(timeout=30)
        with open(err_path, "rb") as f:
            err = f.read().decode(errors="replace").strip()
        if err:
            print("lel-jail stderr:", err[-2000:])
        jail_status = open(status).read().strip()
        if jail_status:
            print("jail status:", jail_status)
        remove_cgroup(cgroup)
        # D251: the CLI's state goes with the session; rmtree unlinks the
        # login symlink and never follows it.
        shutil.rmtree(cfg, ignore_errors=True)


if __name__ == "__main__":
    main()

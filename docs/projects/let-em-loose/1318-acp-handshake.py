#!/usr/bin/python3 -I
"""#1318 toy run, step 3: a no-cost check that `claude-agent-acp` starts under
`lel-jail` with the builder's read and write roots and answers `initialize`
and `session/new`. It never sends `session/prompt`, so no model is asked.

Run inside a delegated user scope (1318-toy-run.sh does it):
  systemd-run --user --scope -p Delegate=yes python3 -I 1318-acp-handshake.py \
      LEL_JAIL GATEWAY MODEL WORKDIR [READ_ROOT]...
GATEWAY is the gateway's literal ip:port, as orch's `--gateway` (#1412 S4).
MODEL is the config's claude-cli model; the session's settings.json names it, as
orch writes it, and `session/new` must report it as the current model.
First, in the same jail, it runs a login shell (D351 item 3: `/etc/profile`
needs `/dev/null`) and checks the jail's network (D322 item 6): a literal
outside address is unreachable, and the in-jail gateway port answers an
unauthenticated POST with 401, refused before the login is used, so no model
is asked. It makes a child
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
GATEWAY_PORT = 18412  # the in-jail listener, orch's `builder/live.rs` GATEWAY_PORT
OUTSIDE = "1.1.1.1"  # a literal outside address the jail must not reach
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


NET_CHECK = (
    "const http=require('http'),net=require('net');"
    f"const out=net.connect({{host:'{OUTSIDE}',port:443,timeout:5000}});"
    "out.on('connect',()=>{console.error('outside: connected');process.exit(1)});"
    "out.on('timeout',()=>{console.error('outside: no answer');process.exit(1)});"
    "out.on('error',e=>{console.error('outside: '+e.code);"
    "const r=http.request(process.env.ANTHROPIC_BASE_URL+'/v1/messages',"
    "{method:'POST',headers:{'content-type':'application/json'}},"
    "res=>{console.error('gateway: '+res.statusCode);process.exit(res.statusCode===401?0:1)});"
    "r.on('error',e=>{console.error('gateway: '+e.code);process.exit(1)});r.end('{}')})"
)


# The 2026-12-07 toy-1412f run: zsh put heredocs in /tmp, which the jail lacks, and left the
# target files empty. Each shell the agent may run must write a heredoc to a file.
HEREDOC_CHECK = ('for s in sh bash zsh; do command -v "$s" >/dev/null || continue; '
                 '"$s" -c \'cat >"$TMPDIR/heredoc" <<EOF\nok\nEOF\n[ "$(cat "$TMPDIR/heredoc")" = ok ]\' '
                 '|| { echo "heredoc failed in $s" >&2; exit 96; }; done; rm -f "$TMPDIR/heredoc"; ')


def net_check(jail: str, gateway: str, work: str, own: str, wt: str, dirs: tuple, extra: list) -> None:
    """D351 item 3: a login shell runs inside the builder's jail, and each shell's
    heredoc writes its file. Then D322 item 6
    and #1412 S4, inside the same jail: an outside address is
    unreachable (refused, not timed out), and the gateway port answers 401 to a
    request without a token. The gateway refuses it before using the login, so it
    is free."""
    status, spec_path, err_path = (os.path.join(work, n) for n in ("net-status", "net.json", "net-stderr"))
    open(status, "w").close()
    cgroup = capped_cgroup(own, "net-check")
    spec = jail_spec(cgroup, status, gateway, wt, dirs, extra)
    spec["args"] = ["-c", 'sh -lc "echo ok >/dev/null" || { echo "login shell failed" >&2; exit 97; }; '
                    + HEREDOC_CHECK + 'exec node -e "$0"', NET_CHECK]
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
    print("net:", err[-500:] or "(no output)")
    if code != 0:
        raise SystemExit(f"STOP: the jail's shell or network check failed (exit {code}): want a "
                         f"working login shell and heredocs, outside unreachable and gateway 401")


def session_dirs(work: str, model: str) -> tuple:
    """The session's own CLAUDE_CONFIG_DIR and TMPDIR, as orch makes them
    (`builder/live.rs` `claude_config`, `write_settings`, `session_tmp`): no
    login, only the model setting, and an empty temp dir (D351 item 2)."""
    cfg, tmp = os.path.join(work, "claude"), os.path.join(work, "tmp")
    os.mkdir(cfg, 0o700)
    os.mkdir(tmp, 0o700)
    with open(os.path.join(cfg, "settings.json"), "w") as f:
        json.dump({"model": model}, f)
    return cfg, tmp


def remove_dirs(dirs: tuple) -> None:
    """D251, D351: the CLI's state and temp files go with the session."""
    for d in dirs:
        shutil.rmtree(d, ignore_errors=True)


def jail_spec(cgroup: str, status: str, gateway: str, wt: str, dirs: tuple, extra: list) -> dict:
    """A jail.json shaped like orch's (`builder/live.rs` `jail_file`), without a
    token: the handshake never asks the model."""
    read = [p for p in SYSTEM if os.path.exists(p)] + extra
    env = {k: os.environ[k] for k in ("PATH", "HOME", "LANG", "TERM") if k in os.environ}
    cfg, tmp = dirs
    env["CLAUDE_CONFIG_DIR"] = cfg
    env["TMPDIR"] = tmp
    env["TMPPREFIX"] = f"{tmp}/zsh"
    env["ANTHROPIC_BASE_URL"] = f"http://127.0.0.1:{GATEWAY_PORT}"
    return {
        "cgroup": cgroup, "status": status, "cwd": wt, "read": read, "write": [wt, cfg, tmp],
        "limits": {"cpu_secs": 600, "memory_bytes": ADDRESS_SPACE, "file_bytes": 4 << 30,
                   "open_files": 4096, "processes": 512},
        "env": env, "token": None, "net": {"gateway": gateway, "listen": GATEWAY_PORT},
        "program": "/bin/sh",
        "args": ["-c", "exec claude-agent-acp <&4 >&4 4>&-"],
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
    jail, gateway, model, work, extra = sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4], sys.argv[5:]
    wt, status, spec_path, err_path = (os.path.join(work, n) for n in ("wt", "status", "jail.json", "stderr"))
    os.makedirs(wt, exist_ok=True)
    own = own_cgroup()
    delegate_memory(own)
    dirs = session_dirs(work, model)
    try:
        net_check(jail, gateway, work, own, wt, dirs, extra)
    except BaseException:
        remove_dirs(dirs)
        raise
    cgroup = capped_cgroup(own, "acp-check")
    open(status, "w").close()
    with open(spec_path, "w") as f:
        json.dump(jail_spec(cgroup, status, gateway, wt, dirs, extra), f)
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
        # The 2026-12-07 runs: the adapter ignored ANTHROPIC_MODEL and chose its own
        # first model, which 404'd. The session must start on the configured one.
        # claude-agent-acp 0.115.0 reports it as the `model` config option's currentValue.
        option = next((o for o in new.get("configOptions") or [] if o.get("id") == "model"), {})
        current = option.get("currentValue") or ""
        print("session/new: model currentValue", current or "(none reported)")
        if model not in current:
            raise SystemExit(f"STOP: the session's model is {current or 'unreported'!r}, not {model!r}")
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
        remove_dirs(dirs)


if __name__ == "__main__":
    main()

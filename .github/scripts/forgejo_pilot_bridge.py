"""Copy GitHub merge-queue enqueues to Forgejo for the shadow pilot (card #1672).

One pass (`--once`, meant for a systemd timer as `forgejo-bridge`):

1. read GitHub's merge queue (read-only GraphQL);
2. for each enqueue not yet in the state file, mirror `main` to Forgejo
   `github/main` and `shadow/main`, push the PR head to `shadow-pr/<attempt>`
   and open a Forgejo PR against `shadow/main`;
3. append one record per copied enqueue to the state file.

The bridge never writes to GitHub. It does not enqueue on the shadow queue and
does not record outcomes; those come after the queue service is chosen. An
attempt id is derived from PR, head and enqueue time, so a PR that re-enters
the queue is a new attempt. A failure stops the pass with a non-zero exit and
is retried next pass: the state record is written last, after every step.

Tokens are read from files and passed to git through the environment, never on
a command line.
"""

from __future__ import annotations

import argparse
import base64
import json
import os
import re
import subprocess
import sys
import urllib.error
import urllib.request
from collections.abc import Callable
from dataclasses import asdict, dataclass
from datetime import datetime
from pathlib import Path

GRAPHQL_URL = "https://api.github.com/graphql"
QUEUE_QUERY = (
    "query($o:String!,$n:String!){repository(owner:$o,name:$n){mergeQueue{"
    "entries(first:50){nodes{enqueuedAt baseCommit{oid} "
    "pullRequest{number headRefOid}}}}}}"
)
SHA = re.compile(r"[0-9a-f]{40}(?:[0-9a-f]{24})?")
TIMEOUT = 30


@dataclass(frozen=True)
class Enqueue:
    """One PR entering GitHub's merge queue."""

    pr: int
    head_sha: str
    base_sha: str
    enqueued_at: str

    @property
    def attempt(self) -> str:
        stamp = int(datetime.fromisoformat(self.enqueued_at).timestamp())
        return f"{self.pr}-{self.head_sha[:12]}-{stamp}"


def parse_queue(payload: dict[str, object]) -> list[Enqueue]:
    """Enqueues from a GraphQL answer; GraphQL errors and bad records raise."""
    if payload.get("errors"):
        raise ValueError(f"GitHub GraphQL errors: {payload['errors']}")
    try:
        nodes = payload["data"]["repository"]["mergeQueue"]["entries"]["nodes"]  # type: ignore[index]
    except (KeyError, TypeError) as exc:
        raise ValueError(f"unexpected GraphQL shape: {exc!r}") from exc
    return [_enqueue(node) for node in nodes]


def _enqueue(node: dict[str, object]) -> Enqueue:
    try:
        pr = node["pullRequest"]  # type: ignore[index]
        head, base = pr["headRefOid"], node["baseCommit"]["oid"]  # type: ignore[index]
        entry = Enqueue(pr["number"], head, base, node["enqueuedAt"])  # type: ignore[arg-type,index]
        datetime.fromisoformat(entry.enqueued_at)
    except (KeyError, TypeError, ValueError) as exc:
        raise ValueError(f"bad queue entry {node!r}: {exc!r}") from exc
    if not (SHA.fullmatch(head) and SHA.fullmatch(base)) or type(entry.pr) is not int or entry.pr <= 0:
        raise ValueError(f"bad queue entry {node!r}")
    return entry


def load_seen(state: Path) -> set[str]:
    """Attempt ids already copied."""
    if not state.exists():
        return set()
    lines = state.read_text(encoding="utf-8").splitlines()
    return {json.loads(line)["attempt"] for line in lines if line.strip()}


def run_once(
    read_queue: Callable[[], list[Enqueue]],
    publish: Callable[[Enqueue], int],
    state: Path,
) -> list[Enqueue]:
    """Copy every unseen enqueue; return the ones copied.

    `publish` pushes the head and opens the Forgejo PR, returning its number.
    A record is appended only after `publish` returns, so a failure leaves the
    enqueue unseen and the next pass retries it.
    """
    seen = load_seen(state)
    copied = []
    for entry in read_queue():
        if entry.attempt in seen:
            continue
        forgejo_pr = publish(entry)
        record = {**asdict(entry), "attempt": entry.attempt, "forgejo_pr": forgejo_pr}
        with state.open("a", encoding="utf-8") as out:
            out.write(json.dumps(record) + "\n")
        copied.append(entry)
    return copied


# ---- adapters: GitHub, git and Forgejo -------------------------------------


def basic_header(user: str, token: str) -> str:
    return "Authorization: Basic " + base64.b64encode(f"{user}:{token}".encode()).decode()


def git(cache: Path, *args: str, header: str | None = None) -> None:
    """Run git in `cache`, passing the auth header through the environment."""
    env = dict(os.environ)
    if header:
        env |= {"GIT_CONFIG_COUNT": "1", "GIT_CONFIG_KEY_0": "http.extraHeader",
                "GIT_CONFIG_VALUE_0": header}
    subprocess.run(["git", "-C", str(cache), *args], check=True, env=env,
                   capture_output=True, text=True, timeout=600)


def http_json(url: str, headers: dict[str, str], body: dict[str, object] | None = None) -> object:
    data = None if body is None else json.dumps(body).encode()
    request = urllib.request.Request(url, data=data, headers=headers | {"Content-Type": "application/json"})
    with urllib.request.urlopen(request, timeout=TIMEOUT) as response:
        return json.load(response)


@dataclass(frozen=True)
class Config:
    repo: str  # owner/name, the same on both forges
    github_token: str
    forgejo_url: str
    forgejo_token: str
    cache: Path


def github_queue(cfg: Config) -> list[Enqueue]:
    owner, name = cfg.repo.split("/")
    payload = http_json(GRAPHQL_URL, {"Authorization": f"Bearer {cfg.github_token}"},
                        {"query": QUEUE_QUERY, "variables": {"o": owner, "n": name}})
    return parse_queue(payload)  # type: ignore[arg-type]


def make_publisher(cfg: Config) -> Callable[[Enqueue], int]:
    gh = basic_header("x-access-token", cfg.github_token)
    fj = basic_header("shadow-bridge", cfg.forgejo_token)
    forgejo_git = f"{cfg.forgejo_url}/{cfg.repo}.git"
    github_git = f"https://github.com/{cfg.repo}.git"

    def publish(entry: Enqueue) -> int:
        if not (cfg.cache / "HEAD").exists():
            cfg.cache.mkdir(parents=True, exist_ok=True)
            git(cfg.cache, "init", "--bare", "-q")
        git(cfg.cache, "fetch", "-q", github_git, "+refs/heads/main:refs/heads/main",
            f"+refs/pull/{entry.pr}/head:refs/pull/{entry.pr}/head", header=gh)
        for target in ("github/main", "shadow/main"):
            git(cfg.cache, "push", "-q", "--force", forgejo_git, f"refs/heads/main:refs/heads/{target}", header=fj)
        branch = f"shadow-pr/{entry.attempt}"
        git(cfg.cache, "push", "-q", forgejo_git, f"{entry.head_sha}:refs/heads/{branch}", header=fj)
        return open_forgejo_pr(cfg, entry, branch)

    return publish


def open_forgejo_pr(cfg: Config, entry: Enqueue, branch: str) -> int:
    url = f"{cfg.forgejo_url}/api/v1/repos/{cfg.repo}/pulls"
    body = {"head": branch, "base": "shadow/main", "title": f"shadow {entry.attempt}"}
    try:
        answer = http_json(url, {"Authorization": f"token {cfg.forgejo_token}"}, body)
    except urllib.error.HTTPError as exc:
        raise RuntimeError(f"Forgejo refused PR for {entry.attempt}: {exc.code} {exc.read()[:200]!r}") from exc
    return int(answer["number"])  # type: ignore[index]


def read_token(path: Path) -> str:
    token = path.read_text(encoding="utf-8").strip()
    if not token:
        raise ValueError(f"{path} is empty")
    return token


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--once", action="store_true", required=True, help="run one pass")
    ap.add_argument("--repo", default="Rusty-Mill/rusty_mill")
    ap.add_argument("--forgejo-url", default="http://127.0.0.1:3000")
    ap.add_argument("--github-token-file", type=Path, default=Path.home() / ".github-token")
    ap.add_argument("--forgejo-token-file", type=Path, default=Path.home() / ".forgejo-token")
    ap.add_argument("--cache", type=Path, default=Path.home() / "mirror.git")
    ap.add_argument("--state", type=Path, default=Path.home() / "attempts.jsonl")
    args = ap.parse_args(argv)
    cfg = Config(args.repo, read_token(args.github_token_file), args.forgejo_url.rstrip("/"),
                 read_token(args.forgejo_token_file), args.cache)
    copied = run_once(lambda: github_queue(cfg), make_publisher(cfg), args.state)
    print(f"copied {len(copied)} enqueue(s)")
    return 0


if __name__ == "__main__":
    sys.exit(main())

"""Copy GitHub merge-queue enqueues to Forgejo for the shadow pilot (card #1672).

One pass (`--once`, meant for a systemd timer as `forgejo-bridge`):

1. mirror GitHub `main` to Forgejo `github/main` and `shadow/main` whenever it
   moved, whether or not anything new is queued;
2. read GitHub's merge queue (read-only GraphQL);
3. for each enqueue not yet in the state file that passes the provenance gate,
   push the exact queued head to `shadow-pr/<attempt>` and open (or recover) a
   Forgejo PR against `shadow/main`;
4. append one record per enqueue to the state file.

Provenance gate (design note, "Cohort"): the runners execute PR code, so an
enqueue is copied only when its head is in the repository itself (not a fork)
and its author is on the trusted list, a file outside the repository. Anything
else, including an entry whose author or fork flag GitHub does not report, is
recorded as `excluded` with a reason (`fork`, `author`, `unverifiable`) and is
never pushed. API errors stop the pass instead of passing an entry.

The PR head is bound to the queue entry's own `headCommit` (GitHub's record of
what it queued): it must equal that commit or be one of its parents, else the
entry is `unverifiable`. An entry with no head commit yet is deferred, not
copied. At publish time the fetched PR ref must still equal that SHA, else the
entry is skipped unrecorded; only the verified queued head is ever pushed.

Every write goes to one place: a loopback or private-address Forgejo origin and
the shadow repository, checked when `Config` is built. Nothing can be written
to GitHub or to any other repository through it.

The bridge does not enqueue on the shadow queue and does not record outcomes;
those come after the queue service is chosen. An attempt id is derived from PR,
head and enqueue time, so a PR that re-enters the queue is a new attempt. A
failure stops the pass with a non-zero exit and is retried next pass: the state
record is written last, after every step.

Tokens are read from files and passed to git through the environment, never on
a command line.
"""

from __future__ import annotations

import argparse
import base64
import ipaddress
import json
import os
import re
import subprocess
import sys
import urllib.error
import urllib.parse
import urllib.request
from collections.abc import Callable
from dataclasses import asdict, dataclass
from datetime import datetime
from pathlib import Path

GRAPHQL_URL = "https://api.github.com/graphql"
QUEUE_QUERY = (
    "query($o:String!,$n:String!){repository(owner:$o,name:$n){mergeQueue{"
    "entries(first:50){nodes{enqueuedAt baseCommit{oid} headCommit{oid parents(first:5){nodes{oid}}} "
    "pullRequest{number headRefOid isCrossRepository author{login}}}}}}}"
)
SHA = re.compile(r"[0-9a-f]{40}(?:[0-9a-f]{24})?")
TIMEOUT = 30
SHADOW_REPO = "rusty-mill/rusty_mill"
SHADOW_BASE = "shadow/main"
PR_PAGE = 50
MAX_PR_PAGES = 40


class Superseded(Exception):
    """The PR head no longer equals the queued head SHA; the entry is not copied."""


@dataclass(frozen=True)
class Enqueue:
    """One PR entering GitHub's merge queue."""

    pr: int
    head_sha: str
    base_sha: str
    enqueued_at: str
    author: str | None = None
    cross_repo: bool | None = None
    group_sha: str | None = None  # the queue entry's own head commit, as GitHub recorded it
    head_pinned: bool | None = None  # True: PR head is that commit or its parent; None: no commit yet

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
        author = (pr.get("author") or {}).get("login")
        cross = pr.get("isCrossRepository")
        group, pinned = _pinned(node.get("headCommit"), head)
        entry = Enqueue(pr["number"], head, base, node["enqueuedAt"],  # type: ignore[arg-type,index]
                        author if isinstance(author, str) and author else None,
                        cross if isinstance(cross, bool) else None, group, pinned)
        datetime.fromisoformat(entry.enqueued_at)
    except (KeyError, TypeError, ValueError) as exc:
        raise ValueError(f"bad queue entry {node!r}: {exc!r}") from exc
    if not (SHA.fullmatch(head) and SHA.fullmatch(base)) or type(entry.pr) is not int or entry.pr <= 0:
        raise ValueError(f"bad queue entry {node!r}")
    return entry


def _pinned(commit: object, head: str) -> tuple[str | None, bool | None]:
    """Bind the PR head to the queue entry's own captured commit.

    `headRefOid` is the PR's *current* head, so it proves nothing about what
    GitHub queued. The entry's `headCommit` is fixed at enqueue time: the PR
    head must be that commit or one of its parents (a merge-group commit has the
    PR head as a parent). No commit yet -> (None, None), retried; present but
    unrelated -> (oid, False), excluded as unverifiable; malformed -> raises.
    """
    if commit is None:
        return None, None
    oid = commit["oid"]  # type: ignore[index]
    parents = [p["oid"] for p in commit["parents"]["nodes"]]  # type: ignore[index]
    if not all(isinstance(x, str) and SHA.fullmatch(x) for x in [oid, *parents]):
        raise ValueError(f"bad headCommit {commit!r}")
    return oid, head == oid or head in parents


def load_trusted(path: Path) -> frozenset[str]:
    """Trusted author logins, one per line; an empty or missing list is an error."""
    lines = (line.strip() for line in path.read_text(encoding="utf-8").splitlines())
    logins = frozenset(line for line in lines if line and not line.startswith("#"))
    if not logins:
        raise ValueError(f"{path} lists no trusted authors")
    return logins


def exclusion_reason(entry: Enqueue, trusted: frozenset[str]) -> str | None:
    """Why `entry` must not run on Hive, or None when it is trusted. Fails closed."""
    if entry.author is None or entry.cross_repo is None or entry.head_pinned is False:
        return "unverifiable"
    if entry.cross_repo:
        return "fork"
    return None if entry.author in trusted else "author"


def load_seen(state: Path) -> set[str]:
    """Attempt ids already copied."""
    if not state.exists():
        return set()
    lines = state.read_text(encoding="utf-8").splitlines()
    return {json.loads(line)["attempt"] for line in lines if line.strip()}


def observed_path(state: Path) -> Path:
    """Ledger of enqueues seen but not copied, beside the state file."""
    return state.with_name(state.name + ".observed")


def load_observed(state: Path) -> set[tuple[str, str]]:
    """(attempt, status) pairs already noted as deferred or superseded."""
    path = observed_path(state)
    if not path.exists():
        return set()
    rows = (json.loads(x) for x in path.read_text(encoding="utf-8").splitlines() if x.strip())
    return {(r["attempt"], r["status"]) for r in rows}


def observe(state: Path, entry: Enqueue, status: str) -> None:
    """Note once that `entry` was `deferred` or `superseded`, without marking it seen.

    The state file stays the completed-attempt set, so a deferred entry is
    still retried. The ledger only keeps the entry from vanishing if it leaves
    the queue before a pass can copy it.
    """
    if (entry.attempt, status) in load_observed(state):
        return
    with observed_path(state).open("a", encoding="utf-8") as out:
        out.write(json.dumps({**asdict(entry), "attempt": entry.attempt, "status": status}) + "\n")


def run_once(
    sync: Callable[[], object],
    read_queue: Callable[[], list[Enqueue]],
    publish: Callable[[Enqueue], int],
    state: Path,
    trusted: frozenset[str],
) -> list[Enqueue]:
    """Sync the mirror, record every unseen enqueue, copy the trusted ones and return them.

    `sync` refreshes the mirrored refs and runs every pass, even with nothing
    new queued. `publish` pushes the exact queued head and opens (or recovers)
    the Forgejo PR, returning its number; it raises `Superseded` when the head
    moved. An entry whose queued head commit is not yet known is deferred, never
    copied. A record is appended only after the entry is excluded or `publish`
    returns, so a failure leaves the enqueue unseen and the next pass retries it.
    Deferred and superseded entries are noted once in a separate observation
    ledger (`observed_path`), never in the state file, so they stay retryable
    and stay visible. Entries wholly between two polls remain unobserved.
    """
    sync()
    seen = load_seen(state)
    copied = []
    for entry in read_queue():
        if entry.attempt in seen:
            continue
        reason = exclusion_reason(entry, trusted)
        if reason is None and entry.head_pinned is None:
            print(f"deferred {entry.attempt}: queue entry has no head commit yet", file=sys.stderr)
            observe(state, entry, "deferred")
            continue
        try:
            extra = {"outcome": "excluded", "reason": reason} if reason else {"forgejo_pr": publish(entry)}
        except Superseded as moved:
            print(f"skipped {entry.attempt}: {moved}", file=sys.stderr)
            observe(state, entry, "superseded")
            continue
        record = {**asdict(entry), "attempt": entry.attempt, **extra}
        with state.open("a", encoding="utf-8") as out:
            out.write(json.dumps(record) + "\n")
        if not reason:
            copied.append(entry)
    return copied


# ---- adapters: GitHub, git and Forgejo -------------------------------------


def basic_header(user: str, token: str) -> str:
    return "Authorization: Basic " + base64.b64encode(f"{user}:{token}".encode()).decode()


GitRunner = Callable[..., str]
HttpFn = Callable[..., object]


def git(cache: Path, *args: str, header: str | None = None) -> str:
    """Run git in `cache`, passing the auth header through the environment."""
    env = dict(os.environ)
    if header:
        env |= {"GIT_CONFIG_COUNT": "1", "GIT_CONFIG_KEY_0": "http.extraHeader",
                "GIT_CONFIG_VALUE_0": header}
    done = subprocess.run(["git", "-C", str(cache), *args], check=True, env=env,
                          capture_output=True, text=True, timeout=600)
    return done.stdout


def http_json(url: str, headers: dict[str, str], body: dict[str, object] | None = None) -> object:
    data = None if body is None else json.dumps(body).encode()
    request = urllib.request.Request(url, data=data, headers=headers | {"Content-Type": "application/json"})
    with urllib.request.urlopen(request, timeout=TIMEOUT) as response:
        return json.load(response)


def validate_destination(url: str, repo: str) -> None:
    """Refuse any write target but the shadow repository on a local Forgejo.

    The origin must be a bare http(s) URL whose host is `localhost` or a
    loopback or private IP, so a mistyped or hostile `--forgejo-url` can never
    point the bridge's writes at GitHub or another forge.
    """
    parts = urllib.parse.urlsplit(url)
    host = parts.hostname
    if (parts.scheme not in ("http", "https") or host is None or parts.username is not None
            or parts.path.strip("/") or parts.query or parts.fragment):
        raise ValueError(f"forgejo url must be a bare http(s) origin, got {url!r}")
    if host != "localhost":
        try:
            ip = ipaddress.ip_address(host)
        except ValueError:
            raise ValueError(f"forgejo host must be localhost or a private IP, got {host!r}") from None
        if not (ip.is_loopback or ip.is_private):
            raise ValueError(f"forgejo host must be loopback or private, got {host!r}")
    if repo.lower() != SHADOW_REPO:
        raise ValueError(f"shadow repo must be {SHADOW_REPO}, got {repo!r}")


@dataclass(frozen=True)
class Config:
    repo: str  # GitHub source, owner/name, read-only
    github_token: str
    forgejo_url: str  # shadow origin, validated on construction
    forgejo_token: str
    cache: Path
    shadow_repo: str = SHADOW_REPO

    def __post_init__(self) -> None:
        validate_destination(self.forgejo_url, self.shadow_repo)

    @property
    def forgejo_git(self) -> str:
        return f"{self.forgejo_url}/{self.shadow_repo}.git"

    @property
    def forgejo_api(self) -> str:
        return f"{self.forgejo_url}/api/v1/repos/{self.shadow_repo}"

    @property
    def github_git(self) -> str:
        return f"https://github.com/{self.repo}.git"


def github_queue(cfg: Config, http: HttpFn = http_json) -> list[Enqueue]:
    owner, name = cfg.repo.split("/")
    payload = http(GRAPHQL_URL, {"Authorization": f"Bearer {cfg.github_token}"},
                   {"query": QUEUE_QUERY, "variables": {"o": owner, "n": name}})
    return parse_queue(payload)  # type: ignore[arg-type]


def ensure_cache(cfg: Config, run: GitRunner) -> None:
    if not (cfg.cache / "HEAD").exists():
        cfg.cache.mkdir(parents=True, exist_ok=True)
        run(cfg.cache, "init", "--bare", "-q")


def make_sync(cfg: Config, run: GitRunner = git) -> Callable[[], bool]:
    """Reset `github/main` and `shadow/main` whenever GitHub `main` moved."""
    gh = basic_header("x-access-token", cfg.github_token)
    fj = basic_header("shadow-bridge", cfg.forgejo_token)
    marker = cfg.cache / "synced-main"

    def sync() -> bool:
        ensure_cache(cfg, run)
        run(cfg.cache, "fetch", "-q", cfg.github_git, "+refs/heads/main:refs/heads/main", header=gh)
        sha = run(cfg.cache, "rev-parse", "refs/heads/main").strip()
        if marker.exists() and marker.read_text(encoding="utf-8").strip() == sha:
            return False
        for target in ("github/main", "shadow/main"):
            run(cfg.cache, "push", "-q", "--force", cfg.forgejo_git, f"{sha}:refs/heads/{target}", header=fj)
        marker.write_text(sha + "\n", encoding="utf-8")
        return True

    return sync


def make_publisher(cfg: Config, run: GitRunner = git, http: HttpFn = http_json) -> Callable[[Enqueue], int]:
    gh = basic_header("x-access-token", cfg.github_token)
    fj = basic_header("shadow-bridge", cfg.forgejo_token)

    def publish(entry: Enqueue) -> int:
        ensure_cache(cfg, run)
        pull = f"refs/pull/{entry.pr}/head"
        run(cfg.cache, "fetch", "-q", cfg.github_git, f"+{pull}:{pull}", header=gh)
        fetched = run(cfg.cache, "rev-parse", pull).strip()
        if fetched != entry.head_sha:
            raise Superseded(f"PR {entry.pr} head is {fetched[:12]}, queued {entry.head_sha[:12]}")
        branch = f"shadow-pr/{entry.attempt}"
        run(cfg.cache, "push", "-q", cfg.forgejo_git, f"{entry.head_sha}:refs/heads/{branch}", header=fj)
        return open_forgejo_pr(cfg, entry, branch, http)

    return publish


def find_forgejo_pr(cfg: Config, branch: str, http: HttpFn = http_json) -> int | None:
    """The shadow PR already opened from `branch`, if any; fails closed when too many to search."""
    headers = {"Authorization": f"token {cfg.forgejo_token}"}
    for page in range(1, MAX_PR_PAGES + 1):
        rows = http(f"{cfg.forgejo_api}/pulls?state=all&limit={PR_PAGE}&page={page}", headers)
        for row in rows:  # type: ignore[attr-defined]
            if row["head"]["ref"] == branch and row["base"]["ref"] == SHADOW_BASE:
                return int(row["number"])
        if len(rows) < PR_PAGE:  # type: ignore[arg-type]
            return None
    raise RuntimeError(f"more than {MAX_PR_PAGES * PR_PAGE} shadow PRs; cannot search for {branch}")


def open_forgejo_pr(cfg: Config, entry: Enqueue, branch: str, http: HttpFn = http_json) -> int:
    """Recover the PR a lost response or earlier crash already created, else open it."""
    existing = find_forgejo_pr(cfg, branch, http)
    if existing is not None:
        return existing
    body = {"head": branch, "base": SHADOW_BASE, "title": f"shadow {entry.attempt}"}
    try:
        answer = http(f"{cfg.forgejo_api}/pulls", {"Authorization": f"token {cfg.forgejo_token}"}, body)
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
    ap.add_argument("--repo", default="Rusty-Mill/rusty_mill", help="GitHub source (read-only)")
    ap.add_argument("--forgejo-url", default="http://127.0.0.1:3000",
                    help="shadow Forgejo origin; loopback or private address only")
    ap.add_argument("--github-token-file", type=Path, default=Path.home() / ".github-token")
    ap.add_argument("--forgejo-token-file", type=Path, default=Path.home() / ".forgejo-token")
    ap.add_argument("--cache", type=Path, default=Path.home() / "mirror.git")
    ap.add_argument("--state", type=Path, default=Path.home() / "attempts.jsonl")
    ap.add_argument("--trusted-file", type=Path, default=Path.home() / "trusted-authors.txt")
    args = ap.parse_args(argv)
    forgejo_url = args.forgejo_url.rstrip("/")
    validate_destination(forgejo_url, SHADOW_REPO)  # before any token is read
    cfg = Config(args.repo, read_token(args.github_token_file), forgejo_url,
                 read_token(args.forgejo_token_file), args.cache)
    trusted = load_trusted(args.trusted_file)
    copied = run_once(make_sync(cfg), lambda: github_queue(cfg), make_publisher(cfg), args.state, trusted)
    print(f"copied {len(copied)} enqueue(s)")
    return 0


if __name__ == "__main__":
    sys.exit(main())

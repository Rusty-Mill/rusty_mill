"""Rusty Mill-only queue adapter; deploy only behind authenticated Dottius ingress."""
import base64
import json
import re
import subprocess
import time
import urllib.error
import urllib.request
from pathlib import Path

ROOT = "/repos/Rusty-Mill/rusty_mill"
INSTALL = 187201990
APP_ID = "5980572"
APP_SLUG = "dottius-queue-pilot"
RULESET = 25803042
PERMS = {"contents": "write", "pull_requests": "write", "merge_queues": "write"}
READ_PR = """query($number:Int!) { repository(owner:"Rusty-Mill",name:"rusty_mill") {
 pullRequest(number:$number) { id headRefOid state isDraft baseRefName
 isMergeQueueEnabled isInMergeQueue autoMergeRequest { enabledAt } } } }"""
ENQUEUE = """mutation($id:ID!,$head:GitObjectID!) {
 enqueuePullRequest(input:{pullRequestId:$id,expectedHeadOid:$head,jump:false}) {
 mergeQueueEntry { id } } }"""


class Refused(Exception):
    """Non-sensitive operational error."""


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *args, **kwargs):
        return None


def github(token, method, path, body=None):
    data = None if body is None else json.dumps(body).encode()
    req = urllib.request.Request(
        "https://api.github.com" + path, data=data, method=method,
        headers={"Authorization": f"Bearer {token}", "Accept": "application/vnd.github+json",
                 "Content-Type": "application/json", "User-Agent": "dottius-rusty-mill-queue",
                 "X-GitHub-Api-Version": "2026-03-10"},
    )
    try:
        with urllib.request.build_opener(NoRedirect).open(req, timeout=15) as response:
            payload = response.read(2 * 1024 * 1024 + 1)
            if len(payload) > 2 * 1024 * 1024:
                raise Refused("GitHub response too large")
            return json.loads(payload) if payload else None
    except urllib.error.HTTPError as err:
        raise Refused(f"GitHub API HTTP {err.code}") from None
    except (OSError, ValueError):
        raise Refused("GitHub API response unavailable") from None


def jwt(sign, now=None):
    def encode(data):
        return base64.urlsafe_b64encode(data).rstrip(b"=")
    now = int(time.time() if now is None else now)
    claims = {"iss": APP_ID, "iat": now - 60, "exp": now + 480}
    msg = encode(b'{"alg":"RS256","typ":"JWT"}') + b"." + encode(json.dumps(claims).encode())
    return (msg + b"." + encode(sign(msg))).decode("ascii")


def credential_signer(credential_directory):
    """Read a service-managed credential via OpenSSL, never into model or logs."""
    key = Path(credential_directory) / "rusty-mill-app.pem"
    def sign(message):
        try:
            return subprocess.run(
                ["/usr/bin/openssl", "dgst", "-sha256", "-sign", str(key)],
                input=message, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                check=True, timeout=5,
            ).stdout
        except (OSError, subprocess.SubprocessError):
            raise Refused("App signing credential unavailable") from None
    return sign


def require(condition, reason):
    if not condition:
        raise Refused(reason)


def submit(number, head, *, enqueue=False, signer, call=github, check_review=None, read_audited_rule=None):
    """Verify or queue one exact head. Never retry an ambiguous mutation.

    A trusted ingress must install the server-side review verifier. The verifier
    must resolve the independent review identity, exact current head and any
    unresolved findings or holds from authoritative records. It must never be
    derived from a caller-supplied assertion. There is no production verifier
    in this draft, so the write path is unavailable to any real caller.
    A second server-only callback reads the current bypass-visible ruleset
    from a trusted operator connection, never using the queue App token.
    """
    require(type(number) is int and 1 <= number <= 999999999, "Invalid PR number")
    require(isinstance(head, str) and re.fullmatch(r"[a-f0-9]{40}", head), "Invalid commit SHA")
    require(type(enqueue) is bool, "Invalid enqueue flag")
    if enqueue:
        require(check_review is not None and check_review(number, head) is True,
                "No trusted independent review clears this exact head")
    require(read_audited_rule is not None, "Trusted ruleset read is unavailable")
    audited = read_audited_rule()
    require(isinstance(audited, dict) and audited.get("id") == RULESET
            and audited.get("bypass_actors") == []
            and isinstance(audited.get("updated_at"), str) and audited["updated_at"],
            "No bypass-visible ruleset evidence")
    perms = PERMS if enqueue else dict.fromkeys(PERMS, "read")
    app_jwt = jwt(signer)
    app = call(app_jwt, "GET", "/app")
    require(app.get("id") == int(APP_ID) and app.get("slug") == APP_SLUG, "Wrong App")
    installation = call(app_jwt, "GET", f"{ROOT}/installation")
    require(installation.get("id") == INSTALL and installation.get("repository_selection") == "selected"
            and installation.get("suspended_at") is None, "Unexpected App installation")
    issued = call(app_jwt, "POST", f"/app/installations/{INSTALL}/access_tokens",
                  {"repositories": ["rusty_mill"], "permissions": perms})
    token = issued.get("token")
    require(isinstance(token, str) and bool(token), "No installation token")
    try:
        grants = issued.get("permissions", {})
        expected = {**perms, "metadata": "read"}
        require(all(grants.get(key) == level for key, level in perms.items())
                and all(expected.get(key) == level for key, level in grants.items()),
                "Unexpected installation token permissions")
        scope = call(token, "GET", "/installation/repositories?per_page=2")
        require(scope.get("total_count") == 1 and [r.get("full_name") for r in
                scope.get("repositories", [])] == ["Rusty-Mill/rusty_mill"], "Unexpected token scope")

        pr = call(token, "GET", f"{ROOT}/pulls/{number}")
        require(pr.get("state") == "open" and pr.get("draft") is False
                and pr.get("mergeable_state") == "clean"
                and pr["head"]["sha"] == head and pr["base"]["ref"] == "main"
                and pr["base"]["repo"]["full_name"] == "Rusty-Mill/rusty_mill",
                "PR is not open, clean and pinned to the reviewed head on main")
        rule = call(token, "GET", f"{ROOT}/rulesets/{RULESET}")
        ref = rule.get("conditions", {}).get("ref_name", {})
        # Narrow App tokens may omit bypass_actors. Omission is not proof of
        # absence; match the independently read, bypass-visible policy.
        policy_keys = ("id", "updated_at", "enforcement", "conditions", "rules")
        require(all(rule.get(k) == audited.get(k) for k in policy_keys)
                and rule.get("enforcement") == "active"
                and ("bypass_actors" not in rule or rule["bypass_actors"] == [])
                and ref.get("include") == ["~DEFAULT_BRANCH"] and ref.get("exclude") == [],
                "Protected ruleset changed or cannot be verified")
        rules = rule.get("rules", [])
        require(any(r["type"] == "merge_queue" and r["parameters"]["merge_method"] == "MERGE"
                    for r in rules)
                and any(r["type"] == "required_status_checks" and
                        {"context": "required-gate", "integration_id": 15368}
                        in r["parameters"]["required_status_checks"] for r in rules),
                "Missing protected merge queue or trusted required gate")
        checks = call(token, "GET", f"{ROOT}/commits/{head}/check-runs?check_name=required-gate&filter=latest")
        rows = checks.get("check_runs", [])
        require(checks.get("total_count") == len(rows) == 1, "Missing or ambiguous check")
        gate = rows[0]
        require(gate.get("name") == "required-gate" and gate.get("head_sha") == head
                and gate.get("status") == "completed" and gate.get("conclusion") == "success"
                and gate.get("app", {}).get("id") == 15368, "Exact-head required gate is not green")
        result = call(token, "POST", "/graphql", {"query": READ_PR, "variables": {"number": number}})
        require(not result.get("errors"), "GitHub rejected PR lookup")
        current = result["data"]["repository"].get("pullRequest") or {}
        require(current.get("state") == "OPEN" and current.get("isDraft") is False
                and current.get("baseRefName") == "main" and current.get("headRefOid") == head
                and current.get("isMergeQueueEnabled") is True and current.get("isInMergeQueue") is False
                and current.get("autoMergeRequest", True) is None and isinstance(current.get("id"), str),
                "PR changed or is already queued")
        if not enqueue:
            return {"status": "verified", "number": number, "head": head}
        try:
            result = call(token, "POST", "/graphql",
                          {"query": ENQUEUE, "variables": {"id": current["id"], "head": head}})
            entry = result["data"]["enqueuePullRequest"]["mergeQueueEntry"]["id"]
            require(not result.get("errors") and isinstance(entry, str) and bool(entry),
                    "Missing queue receipt")
        except (KeyError, TypeError, Refused, OSError, ValueError):
            raise Refused("Enqueue outcome unverified; inspect timeline before any retry") from None
        return {"status": "enqueued", "number": number, "head": head, "entry": entry}
    finally:
        try:
            call(token, "DELETE", "/installation/token")
        except (OSError, Refused):
            # Do not turn a confirmed enqueue into a retryable error.
            pass

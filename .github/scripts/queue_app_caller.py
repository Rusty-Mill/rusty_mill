"""Offline-only prototype of the local, read-only queue caller.

No listener, CLI, production transport, or credentials are installed by this
module. The harness supplies a private Unix listener and fixture dependencies.
"""
import json
import re
import socket
import struct
import time

from queue_app import ROOT, RULESET, INSTALL, PERMS, READ_PR, Refused, submit

_LIMIT = 256
_TIMEOUT = 1.0
_CREDS = struct.Struct("=iII")


def _read_frame(conn):
    deadline = time.monotonic() + _TIMEOUT
    data = bytearray()
    while len(data) <= _LIMIT:
        remaining = deadline - time.monotonic()
        if remaining <= 0:
            raise Refused("Request deadline exceeded")
        conn.settimeout(remaining)
        part = conn.recv(_LIMIT + 1 - len(data))
        if not part:
            return bytes(data)
        data.extend(part)
    raise Refused("Frame too large")


def _unique_fields(fields):
    result = {}
    for key, value in fields:
        if key in result:
            raise Refused("Repeated field")
        result[key] = value
    return result


def _request(data):
    new = json.loads(data.decode("utf-8"), object_pairs_hook=_unique_fields)
    if (type(new) is not dict or set(new) != {"number", "head"}
            or type(new["number"]) is not int or not 1 <= new["number"] <= 999999999
            or type(new["head"]) is not str
            or re.fullmatch(r"[a-f0-9]{40}", new["head"]) is None):
        raise Refused("Invalid request")
    return new["number"], new["head"]


def _peer_uid(conn):
    if (conn.family != socket.AF_UNIX
            or not hasattr(socket, "SO_PEERCRED")):
        raise Refused("Peer credentials unavailable")
    pid, uid, _gid = _CREDS.unpack(
        conn.getsockopt(socket.SOL_SOCKET, socket.SO_PEERCRED, _CREDS.size)
    )
    if pid <= 0 or uid == 0xffffffff:
        raise Refused("Peer credentials unavailable")
    return uid


def _guarded_fixture(transport, number, head):
    gets = {
        "/app", f"{ROOT}/installation", "/installation/repositories?per_page=2",
        f"{ROOT}/pulls/{number}", f"{ROOT}/rulesets/{RULESET}",
        f"{ROOT}/commits/{head}/check-runs?check_name=required-gate&filter=latest",
    }
    tokens = {"repositories": ["rusty_mill"], "permissions": dict.fromkeys(PERMS, "read")}
    query = {"query": READ_PR, "variables": {"number": number}}

    def call(token, method, path, payload=None):
        if not (
            method == "GET" and path in gets and payload is None
            or method == "POST" and path == f"/app/installations/{INSTALL}/access_tokens" and payload == tokens
            or method == "POST" and path == "/graphql" and payload == query
            or method == "DELETE" and path == "/installation/token" and payload is None
        ):
            raise Refused("Not an offline preflight operation")
        return transport(token, method, path, payload)

    return call


def serve_one(conn, *, allowed_uid, fixture_call, fixture_signer, fixture_ruleset):
    """Use one already-accepted private Unix connection; never queue a PR."""
    with conn:
        try:
            if (type(allowed_uid) is not int or not 0 <= allowed_uid < 0xffffffff
                    or _peer_uid(conn) != allowed_uid):
                raise Refused("Caller refused")
            number, head = _request(_read_frame(conn))
            submit(number, head, enqueue=False, signer=fixture_signer,
                   call=_guarded_fixture(fixture_call, number, head),
                   read_audited_rule=fixture_ruleset)
            reply = {"status": "verified", "number": number, "head": head}
        except (OSError, ValueError, Refused, KeyError, TypeError, RecursionError, struct.error):
            reply = {"status": "refused"}
        try:
            conn.settimeout(_TIMEOUT)
            conn.sendall(json.dumps(reply, separators=(",", ":")).encode("ascii"))
        except OSError:
            pass


def check(path, number, head):
    """Request one exact-head check. No write option exists."""
    payload = json.dumps({"number": number, "head": head}, separators=(",", ":")).encode("ascii")
    _request(payload)
    try:
        with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as conn:
            conn.settimeout(_TIMEOUT)
            conn.connect(path)
            conn.sendall(payload)
            conn.shutdown(socket.SHUT_WR)
            reply = json.loads(_read_frame(conn).decode("utf-8"), object_pairs_hook=_unique_fields)
    except (OSError, ValueError, RecursionError) as error:
        raise Refused("Read-only verification unavailable") from error
    if reply != {"status": "verified", "number": number, "head": head}:
        raise Refused("Read-only verification refused")
    return reply

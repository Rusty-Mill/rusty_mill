import json
import os
import socket
import tempfile
import unittest
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from unittest.mock import patch

from queue_app import PERMS, ROOT, RULESET, Refused
from queue_app_caller import check, serve_one
from test_queue_app import GitHub, HEAD


@unittest.skipUnless(hasattr(socket, "SO_PEERCRED"), "Linux peer credentials required")
class CallerTests(unittest.TestCase):
    def setUp(self):
        self.gh = GitHub()
        policy = GitHub()
        policy.bypass = []
        self.policy = policy(None, "GET", f"{ROOT}/rulesets/{RULESET}")
        self.signs = []

    def sign(self, data):
        self.signs.append(data)
        return b"fixture"

    def run_call(self, send, allowed_uid=None):
        uid = os.getuid() if allowed_uid is None else allowed_uid
        with tempfile.TemporaryDirectory() as d, socket.socket(socket.AF_UNIX) as server:
            path = str(Path(d) / "preflight.sock")
            server.bind(path)
            os.chmod(path, 0o600)
            server.listen(1)
            server.settimeout(2)

            def worker():
                conn, _ = server.accept()
                serve_one(conn, allowed_uid=uid, fixture_call=self.gh,
                          fixture_signer=self.sign, fixture_ruleset=lambda: self.policy)

            with patch("urllib.request.build_opener", side_effect=AssertionError("Network transport used")):
                with ThreadPoolExecutor(1) as pool:
                    f = pool.submit(worker)
                    result = send(path)
                    f.result(timeout=3)
                    return result

    def raw(self, payload, uid=None):
        def send(path):
            with socket.socket(socket.AF_UNIX) as conn:
                conn.settimeout(2)
                conn.connect(path)
                try:
                    conn.sendall(payload)
                    conn.shutdown(socket.SHUT_WR)
                    return json.loads(conn.recv(256))
                except (ConnectionResetError, BrokenPipeError):
                    return {"status": "refused"}
        return self.run_call(send, uid)

    def test_real_local_client_uses_read_only_token_and_no_queue_mutation(self):
        self.assertEqual(self.run_call(lambda p: check(p, 1994, HEAD)),
                         {"status": "verified", "number": 1994, "head": HEAD})
        self.assertEqual(self.gh.ops[2][2]["permissions"], dict.fromkeys(PERMS, "read"))
        self.assertFalse(self.gh.mutations())
        self.assertEqual(len(self.signs), 1)

    def test_wrong_peer_is_refused_before_signing(self):
        self.assertEqual(self.raw(json.dumps({"number": 1994, "head": HEAD}).encode(),
                                  (os.getuid() + 1) % 65536), {"status": "refused"})
        self.assertFalse(self.gh.ops)
        self.assertFalse(self.signs)

    def test_bad_shape_never_reaches_dependencies(self):
        for payload in (
            b"{" + b" " * 256,
            b'{"number": true, "head":"main"}', b"not json", b"\xff",
            ('{"number":1,"number":1994,"head":"%s"}' % HEAD).encode(),
            json.dumps({"number": 1994, "head": HEAD, "enqueue": True}).encode(),
            json.dumps({"number": 1994, "head": HEAD, "uid": os.getuid()}).encode(),
        ):
            self.assertEqual(self.raw(payload), {"status": "refused"})
        self.assertFalse(self.gh.ops)
        self.assertFalse(self.signs)

    def test_missing_policy_uses_no_transport(self):
        self.policy.pop("bypass_actors")
        with self.assertRaises(Refused):
            self.run_call(lambda p: check(p, 1994, HEAD))
        self.assertFalse(self.gh.ops)

    def test_stale_policy_and_changed_head_are_refused(self):
        for attr, value in (("ruleset_revision", "stale"), ("actual_head", "b" * 40)):
            self.gh = GitHub()
            setattr(self.gh, attr, value)
            with self.assertRaises(Refused):
                self.run_call(lambda p: check(p, 1994, HEAD))
            self.assertFalse(self.gh.mutations())

    def test_no_kernel_identity_fails_closed(self):
        with patch("queue_app_caller._peer_uid", side_effect=Refused("Unavailable")):
            with self.assertRaises(Refused):
                self.run_call(lambda p: check(p, 1994, HEAD))
        self.assertFalse(self.gh.ops)


class MemoryConn:
    family = socket.AF_UNIX

    def __init__(self, payload, uid=12345):
        self.payload = payload
        self.uid = uid
        self.reply = None

    def __enter__(self):
        return self

    def __exit__(self, *_):
        pass

    def settimeout(self, _):
        pass

    def getsockopt(self, *_):
        import struct
        return struct.pack("=iII", 10, self.uid, 1)

    def recv(self, limit):
        part, self.payload = self.payload[:limit], self.payload[limit:]
        return part

    def sendall(self, data):
        self.reply = json.loads(data)


@unittest.skipUnless(hasattr(socket, "SO_PEERCRED"), "Linux peer credentials required")
class OfflineTests(unittest.TestCase):
    def setUp(self):
        self.gh = GitHub()
        audit = GitHub()
        audit.bypass = []
        self.policy = audit(None, "GET", f"{ROOT}/rulesets/{RULESET}")
        self.payload = json.dumps({"number": 1994, "head": HEAD}).encode()

    def run_frame(self, data, *, uid=12345):
        conn = MemoryConn(data, uid)
        with patch("urllib.request.build_opener", side_effect=AssertionError("Network transport used")):
            serve_one(conn, allowed_uid=12345, fixture_call=self.gh,
                      fixture_signer=lambda _: b"fixture", fixture_ruleset=lambda: self.policy)
        return conn.reply

    def test_verified_uses_no_real_network_or_queue_mutation(self):
        self.assertEqual(self.run_frame(self.payload), {"status": "verified", "number": 1994, "head": HEAD})
        self.assertFalse(self.gh.mutations())
        self.assertEqual(self.gh.ops[2][2]["permissions"], dict.fromkeys(PERMS, "read"))

    def test_rejects_wrong_peer_or_non_exact_request_without_api_calls(self):
        self.assertEqual(self.run_frame(self.payload, uid=12346), {"status": "refused"})
        for extra in (b" " * 256, b","):
            self.assertEqual(self.run_frame(self.payload + extra), {"status": "refused"})
        for key in ("enqueue", "uid"):
            payload = json.dumps({"number": 1994, "head": HEAD, key: True}).encode()
            self.assertEqual(self.run_frame(payload), {"status": "refused"})
        self.assertFalse(self.gh.ops)

    def test_missing_or_stale_policy(self):
        self.policy["updated_at"] = "different"
        self.assertEqual(self.run_frame(self.payload), {"status": "refused"})
        self.assertFalse(self.gh.mutations())
        self.gh.ops.clear()
        del self.policy["bypass_actors"]
        self.assertEqual(self.run_frame(self.payload), {"status": "refused"})
        self.assertFalse(self.gh.ops)

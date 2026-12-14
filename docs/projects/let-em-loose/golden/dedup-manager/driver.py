#!/usr/bin/python3 -I
"""Golden driver for dedup stage 1 (#1238). Run as: driver.py CASE (cwd = candidate tree).

Builds the case's files in a scratch dir from a fixed seed, calls only `seam/run`
(the #1236 contract), prints one normalised JSON object: paths relative to the
scanned root, no ids, no sizes. Exit 1 with a note on stderr if the seam fails.
"""
import hashlib
import json
import os
import random
import shutil
import struct
import subprocess
import sys
import tempfile
import zlib
from pathlib import Path

def _seam() -> Path:
    """`seam/run`; on Windows also `run.exe`, `run.cmd` or `run.bat` (it cannot exec a script by shebang)."""
    base = Path.cwd() / "seam" / "run"
    names = [base] + ([base.with_suffix(x) for x in (".exe", ".cmd", ".bat")] if os.name == "nt" else [])
    return next((n for n in names if n.exists()), base)


SEAM = _seam()


def blob(seed: int, n: int = 4096) -> bytes:
    return random.Random(seed).randbytes(n)


def _chunk(kind: bytes, data: bytes) -> bytes:
    return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))


def pixels(seed: int, w: int = 8, h: int = 8) -> list[bytes]:
    r = random.Random(seed)
    return [r.randbytes(w * 3) for _ in range(h)]


def png(rows: list[bytes], text: dict[str, str] | None = None) -> bytes:
    w, h = len(rows[0]) // 3, len(rows)
    raw = b"".join(b"\0" + row for row in rows)
    meta = b"".join(_chunk(b"tEXt", f"{k}\0{v}".encode()) for k, v in (text or {}).items())
    return (b"\x89PNG\r\n\x1a\n" + _chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0))
            + meta + _chunk(b"IDAT", zlib.compress(raw)) + _chunk(b"IEND", b""))


def bmp(rows: list[bytes]) -> bytes:
    w, h = len(rows[0]) // 3, len(rows)
    pad = b"\0" * (-w * 3 % 4)
    body = b"".join(bytes(b for px in range(w) for b in row[px*3:px*3+3][::-1]) + pad for row in reversed(rows))
    return (b"BM" + struct.pack("<IHHI", 54 + len(body), 0, 0, 54)
            + struct.pack("<IiiHHIIiiII", 40, w, h, 1, 24, 0, len(body), 2835, 2835, 0, 0) + body)


class Env:
    def __init__(self) -> None:
        self.base = Path(tempfile.mkdtemp(prefix="golden-")).resolve()
        self.root, self.state, self.q = self.base / "root", self.base / "state", self.base / "q"
        self.root.mkdir()
        self.cleanup: list[Path] = []

    def put(self, rel: str, data: bytes, where: Path | None = None) -> Path:
        p = (where or self.root) / rel
        p.parent.mkdir(parents=True, exist_ok=True)
        p.write_bytes(data)
        return p

    def seam(self, *args: str, ok: tuple[int, ...] = (0,)) -> subprocess.CompletedProcess:
        r = subprocess.run([str(SEAM), *args], capture_output=True, text=True)
        if r.returncode not in ok:
            sys.exit(f"seam {args[0]} exited {r.returncode}")
        return r

    def scan(self) -> list[dict]:
        out = json.loads(self.seam("scan", "--state", str(self.state), str(self.root)).stdout)
        return out["groups"]

    def rel(self, p: str) -> str:
        q = Path(p) if os.path.isabs(p) else Path.cwd() / p
        return Path(os.path.relpath(os.path.realpath(q), self.root)).as_posix()

    def shape(self, groups: list[dict]) -> list[dict]:
        out = []
        for g in groups:
            files = sorted(self.rel(f["path"]) for f in g["files"])
            out.append({"kind": g["kind"], "files": files, "keeper_in_group": self.rel(g["keeper"]) in files,
                        "reason_given": bool(g.get("keeper_reason"))})
        return sorted(out, key=lambda g: g["files"])

    def scan_roots(self, roots: dict[str, Path]) -> list[dict]:
        a = ["scan", "--state", str(self.state), *map(str, roots.values())]
        return json.loads(self.seam(*a).stdout)["groups"]

    def label(self, roots: dict[str, Path], p: str) -> str:
        """`<root label>/<path under that root>`, whichever name the seam printed."""
        q = Path(p) if os.path.isabs(p) else Path.cwd() / p
        for lab, root in roots.items():
            for r, x in ((root, q), (Path(os.path.realpath(root)), Path(os.path.realpath(q)))):
                try:  # different drives or mounts raise: not under this root
                    if os.path.normcase(os.path.commonpath([x, r])) == os.path.normcase(str(r)):
                        return f"{lab}/{Path(os.path.relpath(x, r)).as_posix()}"
                except ValueError:
                    continue
        sys.exit(f"path {p} is under no scanned root")

    def shape_roots(self, groups: list[dict], roots: dict[str, Path]) -> list[dict]:
        out = []
        for g in groups:
            files = sorted(self.label(roots, f["path"]) for f in g["files"])
            out.append({"kind": g["kind"], "files": files,
                        "keeper_in_group": self.label(roots, g["keeper"]) in files,
                        "reason_given": bool(g.get("keeper_reason"))})
        return sorted(out, key=lambda g: g["files"])

    def tree(self) -> dict[str, str]:
        return {self.rel(str(p)): hashlib.sha256(p.read_bytes()).hexdigest()
                for p in sorted(self.root.rglob("*")) if p.is_file() and not p.is_symlink()}

    def quarantine(self, groups: list[dict], confirm: bool = True) -> subprocess.CompletedProcess:
        a = ["quarantine", "--state", str(self.state), "--into", str(self.q)]
        if confirm:
            a += ["--confirm", *[g["id"] for g in groups]]
        return self.seam(*a, ok=(0, 2))

    def q_files(self) -> list[Path]:
        return [p for p in sorted(self.q.rglob("*")) if p.is_file()] if self.q.exists() else []


# ---- cases: each returns the JSON object to print

def three_videos(e: Env):
    v = blob(1, 65536)
    for d in "abc":
        e.put(f"{d}/clip.mp4", v)
    return e.shape(e.scan())


def renamed(e: Env):
    v = blob(2)
    for n in ("holiday.mov", "IMG_0042.mov", "final copy (2).mov"):
        e.put(n, v)
    return e.shape(e.scan())


def img_bare_copy(e: Env):
    rows = pixels(3)
    e.put("beach.jpg.png", png(rows, {"Make": "Canon", "DateTime": "2020:07:01", "GPS": "51.5,-0.1"}))
    e.put("copy (2).png", png(rows))
    g = e.scan()
    s = e.shape(g)
    s[0]["keeper_is_richer"] = e.rel(g[0]["keeper"]) == "beach.jpg.png"
    return s


def img_both_tagged(e: Env):
    rows = pixels(4)
    e.put("a.png", png(rows, {"Make": "Canon"}))
    e.put("b.png", png(rows, {"Software": "Editor", "Comment": "x"}))
    return e.shape(e.scan())


def same_name_size(e: Env):
    e.put("a/data.bin", blob(5))
    e.put("b/data.bin", blob(6))
    return e.shape(e.scan())


def similar_pixels(e: Env):
    rows = pixels(7)
    other = [bytearray(r) for r in rows]
    other[3][5] ^= 1
    e.put("a.png", png(rows))
    e.put("b.png", png([bytes(r) for r in other]))
    return e.shape(e.scan())


def resized(e: Env):
    small = pixels(8, 8, 8)
    big = [b"".join(r[i:i+3] * 2 for i in range(0, len(r), 3)) for r in small for _ in (0, 1)]
    e.put("small.png", png(small))
    e.put("big.png", png(big))
    return e.shape(e.scan())


def container_swap(e: Env):
    payload = blob(9, 32768)
    e.put("clip.mkv", b"\x1a\x45\xdf\xa3" + payload)
    e.put("clip.mp4", b"\0\0\0\x18ftypmp42" + payload)
    return e.shape(e.scan())


def no_move_before_confirm(e: Env):
    v = blob(10)
    for d in "abc":
        e.put(f"{d}/x.bin", v)
    before, g = e.tree(), e.scan()
    found = [sorted(e.rel(f["path"]) for f in x["files"]) for x in g]
    e.quarantine(g, confirm=False)
    return {"initial_group_found": found == [["a/x.bin", "b/x.bin", "c/x.bin"]],
            "tree_unchanged": e.tree() == before, "quarantine_empty": not e.q_files()}


def last_copy_kept(e: Env):
    v = blob(11)
    for d in "abc":
        e.put(f"{d}/x.bin", v)
    g = e.scan()
    e.quarantine(g)
    left = [p for p in e.root.rglob("*") if p.is_file()]
    return {"copies_left": len(left), "copies_quarantined": len(e.q_files()),
            "keeper_still_in_place": e.rel(g[0]["keeper"]) in {e.rel(str(p)) for p in left}}


def quarantine_restorable(e: Env):
    v = blob(12)
    paths = {f"{d}/x.bin" for d in "abc"}
    for d in "abc":
        e.put(f"{d}/x.bin", v)
    e.put("solo.bin", blob(13))
    outside = e.put("outside.bin", blob(14), e.base)
    outside_hash = hashlib.sha256(outside.read_bytes()).hexdigest()
    h = lambda p: hashlib.sha256(p.read_bytes()).hexdigest()
    before = e.tree()
    g = e.scan()
    keeper = e.rel(g[0]["keeper"])
    moved = paths - {keeper}
    e.quarantine(g)
    mid = e.tree()
    q_hashes = sorted(h(p) for p in e.q_files())
    e.seam("purge", "--into", str(e.q), "--confirm")
    return {
        "exactly_non_keepers_left_root": keeper in paths and set(before) - set(mid) == moved,
        "quarantine_holds_their_bytes": q_hashes == sorted(before[m] for m in moved) and len(moved) == 2,
        "root_otherwise_unchanged": all(mid[k] == before[k] for k in mid),
        "purge_emptied_quarantine": not e.q_files(),
        "purge_left_root_map_identical": e.tree() == mid,
        "purge_left_outside_identical": outside.exists() and h(outside) == outside_hash,
    }


def keeper_untouched(e: Env):
    v = blob(15)
    for d in "abc":
        e.put(f"{d}/x.bin", v)
    g = e.scan()
    k = Path(e.root / e.rel(g[0]["keeper"]))
    mtime = k.stat().st_mtime_ns
    e.quarantine(g)
    return {"keeper_exists": k.exists(), "keeper_bytes_same": k.read_bytes() == v,
            "keeper_mtime_same": k.stat().st_mtime_ns == mtime}


def link_outside_root(e: Env):
    outside = e.base / "elsewhere"
    e.put("x.bin", blob(16), outside)
    e.put("own.bin", blob(16))
    (e.root / "linkdir").symlink_to(outside, target_is_directory=True)
    (e.root / "linkfile.bin").symlink_to(outside / "x.bin")
    return e.shape(e.scan())


def only_outside_roots(e: Env):
    e.put("a.bin", blob(17))
    e.put("a.bin", blob(17), e.base / "not-scanned")
    return e.shape(e.scan())


def empty_files(e: Env):
    e.put("a/empty.txt", b"")
    e.put("b/empty.txt", b"")
    return e.shape(e.scan())


def png_vs_bmp(e: Env):
    rows = pixels(18)
    e.put("a.png", png(rows))
    e.put("a.bmp", bmp(rows))
    return e.shape(e.scan())


# ---- Windows cases (#1238). On Windows they use a real SMB share named by two
# env vars (UNC name and mapped drive letter of the SAME folder, writable test
# share). Elsewhere they run on Linux stand-ins (a second root, a symlink alias,
# a symlink) so the case stays runnable in CI; only a Windows run proves the
# Windows semantics.

WIN = os.name == "nt"


def share_dirs(e: Env) -> tuple[Path, Path]:
    """(UNC view, mapped-drive view) of one fresh, empty folder on the share."""
    if not WIN:
        real = e.base / "share"
        real.mkdir()
        alias = e.base / "mapped"
        alias.symlink_to(real, target_is_directory=True)
        return real, alias
    try:
        unc, drive = Path(os.environ["GOLDEN_SHARE_UNC"]), Path(os.environ["GOLDEN_SHARE_DRIVE"])
    except KeyError as k:
        sys.exit(f"Windows cases need {k.args[0]} (UNC name and mapped drive of one test share)")
    sub = f"golden-{e.base.name}"
    (unc / sub).mkdir()
    e.cleanup.append(unc / sub)
    return unc / sub, drive / sub


def cross_share(e: Env):
    local, (share, _) = e.base / "local", share_dirs(e)
    v = blob(5, 65536)
    e.put("clip.mp4", v, local)
    e.put("clip.mp4", v, share)
    e.put("only-on-share.bin", blob(51), share)
    roots = {"local": local, "share": share}
    return e.shape_roots(e.scan_roots(roots), roots)


COPIES = ["a.bin", "sub/a.bin"]  # the two distinct files unc_vs_mapped creates


def copies(e: Env, group: dict, roots: dict[str, Path] | None = None) -> list[str]:
    """Distinct files in a group by path inside the share folder, whichever name (UNC or drive) the seam printed.

    A group of two aliases of ONE file gives ["a.bin", "a.bin"] (or fewer after dedup), never COPIES;
    four paths (both names of both files) give duplicates, so they fail too.
    """
    if roots is None:  # already shaped: labels are "root/<path>"
        return sorted(f.split("/", 1)[1] for f in group["files"])
    return sorted(e.label(roots, f["path"]).split("/", 1)[1] for f in group["files"])


def unc_vs_mapped(e: Env):
    unc, mapped = share_dirs(e)
    v = blob(16)
    e.put("a.bin", v, unc)
    e.put("sub/a.bin", v, unc)
    ru, rm = {"root": unc}, {"root": mapped}
    by_unc = e.shape_roots(e.scan_roots(ru), ru)
    by_map = e.shape_roots(e.scan_roots(rm), rm)
    rb = {"unc": unc, "mapped": mapped}
    both = e.scan_roots(rb)
    return {"unc_one_group_of_two": len(by_unc) == 1 and copies(e, by_unc[0]) == COPIES,
            "same_groups_by_either_name": by_unc == by_map,
            "both_names_one_group_of_two_files": len(both) == 1 and copies(e, both[0], rb) == COPIES}


def junction_outside_root(e: Env):
    outside = e.base / "elsewhere"
    e.put("x.bin", blob(16), outside)
    e.put("own.bin", blob(16))
    if WIN:
        r = subprocess.run(["cmd", "/c", "mklink", "/J", str(e.root / "linkdir"), str(outside)],
                           capture_output=True, text=True)
        if r.returncode:
            sys.exit(f"mklink /J failed: {r.stderr.strip()}")
    else:
        (e.root / "linkdir").symlink_to(outside, target_is_directory=True)
    return e.shape(e.scan())


CASES = {f.__name__: f for f in (three_videos, renamed, img_bare_copy, img_both_tagged, same_name_size,
                                 similar_pixels, resized, container_swap, no_move_before_confirm,
                                 last_copy_kept, quarantine_restorable, keeper_untouched,
                                 link_outside_root, only_outside_roots, empty_files, png_vs_bmp,
                                 cross_share, unc_vs_mapped, junction_outside_root)}

if __name__ == "__main__":
    if len(sys.argv) != 2 or sys.argv[1] not in CASES:
        sys.exit(f"usage: driver.py {'|'.join(CASES)}")
    env = Env()
    try:
        print(json.dumps(CASES[sys.argv[1]](env), sort_keys=True))
    finally:
        for p in env.cleanup:
            shutil.rmtree(p, ignore_errors=True)
        shutil.rmtree(env.base, ignore_errors=True)

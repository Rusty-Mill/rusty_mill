"""Kick tick, corner clearance and spin error of the corner probes (cards #1906, #208).

    python -I tools/rb_tape_bot/corner_kick.py <rb-verify> [probe_corner_*]...

For each probe: the first tick where the car's vz rises (gravity only lowers it) in the game
capture (fixtures/) and in the port (`rb-verify --scenario`), the lowest hitbox corner's clearance
over the floor in the game one frame before its kick, and the angular-velocity error between port
and game two ticks after the game's kick. The capture is lagged against the port by `lag` ticks
(game tick = port tick + lag, game ticks from frame timestamps because the capture has a 5-tick hole), taken from the scenario scoring.
"""
import itertools
import json
import math
import pathlib
import re
import subprocess
import sys

BOT = pathlib.Path(__file__).resolve().parent
HALF = (60.2535, 43.3497, 19.32955)
OFF = (13.8757, 0.0, 20.755)
RV = sys.argv[1]
NAMES = sys.argv[2:] or [p.stem for p in sorted((BOT / "experiments").glob("probe_corner_*.json"))]
ROW = re.compile(r"^\s*(\d+)\s+\(([^)]*)\)\s+\(([^)]*)\)\s+\(([^)]*)\)")


def clearance(car):
    q = car["rotation"]
    x, y, z, w = q["x"], q["y"], q["z"], q["w"]
    m = [[1 - 2 * (y * y + z * z), 2 * (x * y - z * w), 2 * (x * z + y * w)],
         [2 * (x * y + z * w), 1 - 2 * (x * x + z * z), 2 * (y * z - x * w)],
         [2 * (x * z - y * w), 2 * (y * z + x * w), 1 - 2 * (x * x + y * y)]]
    best = 1e9
    for s in itertools.product((-1, 1), repeat=3):
        loc = [OFF[i] + s[i] * HALF[i] for i in range(3)]
        best = min(best, car["position"]["z"] + sum(m[2][j] * loc[j] for j in range(3)))
    return best


def kick(vz, first=1):
    for i in range(first, len(vz)):
        if vz[i] - vz[i - 1] > 0:
            return i
    return None


def lag_of(name):
    run = subprocess.run([RV, "--scenario", str(BOT / "experiments" / f"{name}.json"), "--against",
                          str(BOT / "fixtures" / f"{name}.jsonl"), "1"], capture_output=True, text=True)
    m = re.search(r"lag (\d+) ticks", run.stdout)
    return int(m.group(1)) if m else 0


print("probe | lag | game kick | port kick | clearance@kick-1 (uu) | spin err 2 ticks on (rad/s) | game vz before/after | port vz before/after")
for name in NAMES:
    game = [json.loads(l) for l in open(BOT / "fixtures" / f"{name}.jsonl")]
    port = subprocess.run([RV, "--scenario", str(BOT / "experiments" / f"{name}.json"), "1"],
                          capture_output=True, text=True).stdout.splitlines()
    rows = [m for m in map(ROW.match, port) if m]
    pvz = [float(m[3].split(",")[2]) for m in rows]
    pspin = [[float(v) for v in m[4].split(",")] for m in rows]
    lag = lag_of(name)
    gcars = [f["cars"][0] for f in game]
    ticks = [round((f["timestamp_secs"] - game[0]["timestamp_secs"]) * 120) for f in game]  # the capture has holes
    gvz = [c["velocity"]["z"] for c in gcars]
    gk = kick(gvz, 1)
    pk = kick(pvz)
    if gk is None or pk is None:
        print(f"{name} | {lag} | {gk} | {pk} | no kick found")
        continue
    # game frame gk is port tick gk - lag
    gt = ticks[gk] - lag
    clr = clearance(gcars[gk - 1])
    t = next((i for i, k in enumerate(ticks) if k >= ticks[gk] + 2), len(gcars) - 1)
    gs = [gcars[t]["angular_velocity"][a] for a in "xyz"]
    ps = pspin[min(gt + 2, len(pspin) - 1)]
    err = math.dist(gs, ps)
    print(f"{name} | {lag} | {gt} | {pk} | {clr:.2f} | {err:.2f} | {gvz[gk - 1]:.0f}/{gvz[gk]:.0f} | {pvz[pk - 1]:.0f}/{pvz[pk]:.0f}")

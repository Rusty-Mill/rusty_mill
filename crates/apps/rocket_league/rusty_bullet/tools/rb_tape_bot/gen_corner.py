"""Generates the car-box-corner floor-contact probes (cards #1906, #208) into experiments/.

    python -I tools/rb_tape_bot/gen_corner.py <path to rb-verify> <path to onewheellanding06.jsonl>

Both events come from onewheellanding06 (crates/rb_capture_ingest/fixtures/human/raw):
  rest   22.15 s: the car rests on one box corner 0.33 uu above the floor.
  bounce  5.90 s: the car falls corner-first at about -108 uu/s.
Each probe keeps the capture's pose (rotation) and lifts or drops the car so the lowest hitbox
corner has a chosen clearance, then sets the velocity and spin exactly, so the port can be
seeded identically. The tape is neutral: the car just falls and lands.
"""
import itertools
import json
import pathlib
import subprocess
import sys

OUT = pathlib.Path(__file__).resolve().parent / "experiments"
RV, CAP = sys.argv[1], sys.argv[2]
HALF = (60.2535, 43.3497, 19.32955)
OFF = (13.8757, 0.0, 20.755)
FAR_BALL = {"location": [3500, 3500, 93.15], "velocity": [0, 0, 0]}
TICKS = 150


def frames():
    return [json.loads(line) for line in open(CAP)]


def rot(q):
    x, y, z, w = q["x"], q["y"], q["z"], q["w"]
    return [[1 - 2 * (y * y + z * z), 2 * (x * y - z * w), 2 * (x * z + y * w)],
            [2 * (x * y + z * w), 1 - 2 * (x * x + z * z), 2 * (y * z - x * w)],
            [2 * (x * z - y * w), 2 * (y * z + x * w), 1 - 2 * (x * x + y * y)]]


def clearance(car):
    m = rot(car["rotation"])
    best = 1e9
    for s in itertools.product((-1, 1), repeat=3):
        loc = [OFF[i] + s[i] * HALF[i] for i in range(3)]
        best = min(best, car["position"]["z"] + sum(m[2][j] * loc[j] for j in range(3)))
    return best


def cut(t):
    """The scenario `rb-verify --scenario-from` cuts at capture time t, and the capture's car there."""
    out = subprocess.run([RV, "--scenario-from", CAP, str(t), str(t + 0.05), "x"], capture_output=True, text=True).stdout
    sc = json.loads(out)
    car = next(f["cars"][0] for f in frames() if abs(f["timestamp_secs"] - t) < 0.002)
    return sc, car


def probe(name, base, car, clear, vel, spin, what):
    sc = json.loads(json.dumps(base))
    sc["name"] = f"{name}: {what} (cards #1906, #208; from onewheellanding06)"
    sc["settle_ticks"] = 0
    sc["car"]["location"][2] = round(base["car"]["location"][2] + clear - clearance(car), 3)
    sc["car"]["velocity"] = [round(v, 3) for v in vel]
    sc["car"]["angular_velocity"] = [round(v, 3) for v in spin]
    sc["car"]["boost"] = 0
    sc["ball"] = FAR_BALL
    sc["steps"] = [{"ticks": TICKS}]
    (OUT / f"{name}.json").write_bytes((json.dumps(sc, indent=2) + "\n").encode())
    print(f"{name}: z {sc['car']['location'][2]} clearance {clear}")


def v(c, k):
    return [c[k]["x"], c[k]["y"], c[k]["z"]] if k == "velocity" else [c[k]["x"], c[k]["y"], c[k]["z"]]


# (a) rest on a corner: pose of 22.15 s, no motion, clearance 0.2 to 1.0 uu
base, car = cut(22.15)
for cl in (0.2, 0.33, 0.6, 1.0):
    probe(f"probe_corner_rest_{int(cl * 100):03d}", base, car, cl, (0, 0, 0), (0, 0, 0),
          f"car at rest on a box corner {cl} uu above the floor")
# the recorded state itself, to repeat the event as it was (vz and spin kept)
b2, c2 = cut(22.1334)
probe("probe_corner_rest_event", b2, c2, clearance(c2), v(c2, "velocity"), v(c2, "angular_velocity"),
      "the 22.133 s state of the recording (vz 13.8), corner 0.33 uu up")
# (b) corner bounce: pose of 5.90 s, corner 6 uu up, falling at 60, 120 and 200 uu/s
b3, c3 = cut(5.9)
for vz in (60, 120, 200):
    vel = v(c3, "velocity")
    vel[2] = -float(vz)
    probe(f"probe_corner_bounce_{vz}", b3, c3, 6.0, vel, v(c3, "angular_velocity"),
          f"car falls corner-first at {vz} uu/s, corner 6 uu above the floor")
# the recorded state itself
b4, c4 = cut(5.8917)
probe("probe_corner_bounce_event", b4, c4, clearance(c4), v(c4, "velocity"), v(c4, "angular_velocity"),
      "the 5.892 s state of the recording (vz -103), corner 2 uu up")

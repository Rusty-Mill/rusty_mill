"""Second batch of corner probes: the recording's own inputs (cards #1906, #208).

    python -I tools/rb_tape_bot/gen_corner_input.py <rb-verify> <onewheellanding06.jsonl>

The first batch (gen_corner.py) used neutral tapes and matched the port. The recording was not
neutral: at 22.1-22.19 s the human held throttle 1, pitch -1, roll -1 on the corner; at 5.925 s
jump was pressed one frame before the 5.933 s bounce. `rb-verify --scenario-from` keeps the
recorded inputs, so these probes replay them from the recorded state, plus variants:
  rest:   the 22.15 s pose at 0.2-1.0 uu corner clearance, zero motion, throttle 1 / pitch -1 / roll -1.
  bounce: the 5.892 s state with the jump pressed 2, 3 (recorded), 4 and 5 ticks in.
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
HOLD = {"throttle": 1.0, "steer": 0.0, "pitch": -1.0, "yaw": 0.0, "roll": -1.0, "jump": False, "boost": False, "handbrake": False}


def clearance(car):
    q = car["rotation"]
    x, y, z, w = q["x"], q["y"], q["z"], q["w"]
    m = [[1 - 2 * (y * y + z * z), 2 * (x * y - z * w), 2 * (x * z + y * w)],
         [2 * (x * y + z * w), 1 - 2 * (x * x + z * z), 2 * (y * z - x * w)],
         [2 * (x * z - y * w), 2 * (y * z + x * w), 1 - 2 * (x * x + y * y)]]
    return min(car["position"]["z"] + sum(m[2][j] * (OFF[j] + s[j] * HALF[j]) for j in range(3))
               for s in itertools.product((-1, 1), repeat=3))


def cut(t):
    out = subprocess.run([RV, "--scenario-from", CAP, str(t), str(t + 0.1), "x"], capture_output=True, text=True).stdout
    car = next(json.loads(l)["cars"][0] for l in open(CAP) if abs(json.loads(l)["timestamp_secs"] - t) < 0.002)
    return json.loads(out), car


def write(name, sc, what):
    sc["name"] = f"{name}: {what} (cards #1906, #208; from onewheellanding06)"
    sc["settle_ticks"] = 0
    sc["ball"] = FAR_BALL
    (OUT / f"{name}.json").write_bytes((json.dumps(sc, indent=2) + "\n").encode())
    print(name, sum(s["ticks"] for s in sc["steps"]), "ticks of tape")


# rest, with the human's inputs held
base, car = cut(22.15)
for cl in (0.2, 0.33, 0.6, 1.0):
    sc = json.loads(json.dumps(base))
    sc["car"].update(velocity=[0, 0, 0], angular_velocity=[0, 0, 0], boost=0)
    sc["car"]["location"][2] = round(base["car"]["location"][2] + cl - clearance(car), 3)
    sc["steps"] = [dict(HOLD, ticks=TICKS)]
    write(f"probe_cornerin_rest_{int(cl * 100):03d}", sc, f"corner {cl} uu up, at rest, throttle 1 / pitch -1 / roll -1 held")
# the recorded state and inputs, as they were
sc, c = cut(22.1334)
sc["steps"].append(dict(HOLD, ticks=TICKS - sum(s["ticks"] for s in sc["steps"])))
write("probe_cornerin_rest_event", sc, "the 22.133 s state with the recorded inputs held")
# bounce, with the recorded jump (and the jump 1-2 ticks earlier or later)
base, car = cut(5.8917)
rec = {"throttle": 0.0, "steer": -1.0, "pitch": 0.0, "yaw": -1.0, "roll": 0.0, "boost": False, "handbrake": False}
for lead, tag in ((3, "event"), (2, "jump2"), (4, "jump4"), (5, "jump5")):
    sc = json.loads(json.dumps(base))
    sc["steps"] = [dict(rec, jump=False, ticks=lead), dict(rec, jump=True, ticks=8), dict(rec, jump=False, ticks=TICKS - lead - 8)]
    write(f"probe_cornerin_bounce_{tag}", sc, f"the 5.892 s state, jump pressed {lead} ticks in" + (" (recorded)" if tag == "event" else ""))

"""Generates the airborne-car-into-resting-ball probes (card #208) into experiments/.

    python -I tools/rb_tape_bot/gen_airhit.py <path to rb-verify>

Each probe starts the car rolling at the ball at a set speed (no settle, no
boost), presses jump JUMP_LEAD ticks before the port's contact tick, and holds
it for 10 ticks. The contact tick is found by running the no-jump twin in the
port, so the tape lands the jump a few ticks before the real hit. The capture
is the test: measure the ball's move on the hit tick against (post-hit v * dt).
"""
import json
import pathlib
import re
import subprocess
import sys

OUT = pathlib.Path(__file__).resolve().parent / "experiments"
RV = sys.argv[1]
BALL_Y = -1000.0
TOTAL = 300
# (name, speed uu/s, boost above 2000, ball x offset, jump lead ticks)
PROBES = [
    ("probe_airhit_800", 800, 0.0, 3),
    ("probe_airhit_1400", 1400, 0.0, 3),
    ("probe_airhit_2000", 2000, 0.0, 3),
    ("probe_airhit_1400_off", 1400, 40.0, 3),
    ("probe_airhit_1400_lead2", 1400, 0.0, 2),
    ("probe_airhit_1400_lead4", 1400, 0.0, 4),
]


def scenario(name, speed, bx, start_y, steps):
    return {
        "name": f"{name}: car at {speed} uu/s, jump just before a resting ball (card #208)",
        "settle_ticks": 0,
        "car": {
            "location": [0, start_y, 17],
            "rotation": [0, 1.5708, 0],
            "velocity": [0, speed, 0],
            "angular_velocity": [0, 0, 0],
            "boost": 0,
        },
        "ball": {"location": [bx, BALL_Y, 93.15], "velocity": [0, 0, 0]},
        "steps": steps,
    }


def hit_tick(sc):
    p = OUT / "_tmp_airhit.json"
    p.write_text(json.dumps(sc))
    out = subprocess.run([RV, "--scenario", str(p), "1"], capture_output=True, text=True).stdout
    p.unlink()
    prev = None
    for line in out.splitlines():
        m = re.match(r"\s*(\d+)\s+\(\s*[-\d.]+,\s*([-\d.]+),\s*[-\d.]+\)\s+\(\s*[-\d.]+,\s*([-\d.]+),", line)
        if not m:
            continue
        t, vy = int(m.group(1)), float(m.group(3))
        if prev is not None and prev - vy > 15:
            return t
        prev = vy
    raise SystemExit("no hit found")


for name, speed, bx, lead in PROBES:
    DRIVE = {"throttle": 1, "boost": True} if speed >= 2000 else {"throttle": 1}
    # Aim to hit about tick 150: start far enough back.
    start_y = BALL_Y - 205 - speed * 100 / 120
    twin = scenario(name, speed, bx, start_y, [{"ticks": TOTAL, **DRIVE}])
    ht = hit_tick(twin)
    steps = [{"ticks": ht - lead, **DRIVE}, {"ticks": 10, **DRIVE, "jump": True},
             {"ticks": TOTAL - (ht - lead) - 10, **DRIVE}]
    sc = scenario(name, speed, bx, start_y, steps)
    sc["name"] += f"; port hit tick {ht}, jump at {ht - lead}"
    (OUT / f"{name}.json").write_text(json.dumps(sc, indent=2) + "\n", newline="\n") if False else (OUT / f"{name}.json").write_bytes((json.dumps(sc, indent=2) + "\n").encode())
    print(name, "hit tick", ht, "jump at", ht - lead)

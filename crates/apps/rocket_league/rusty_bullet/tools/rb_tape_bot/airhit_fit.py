"""Per-capture hit-tick measures for the airborne-hit probes (card #208).

    python -I tools/rb_tape_bot/airhit_fit.py <capture.jsonl>...

Prints, for the first frame where the ball leaves rest: ball move that frame
over (post-hit speed * frame dt), the car's z and air state, and the time since
the jump press (in 120 Hz ticks).
"""
import json
import math
import sys


def load(p):
    return [json.loads(l) for l in open(p)]


def speed(v):
    return math.sqrt(v["x"] ** 2 + v["y"] ** 2 + v["z"] ** 2)


for p in sys.argv[1:]:
    fr = load(p)
    # skip the kickoff phase: the tape starts when the car is near its start state
    start = next(i for i, f in enumerate(fr) if f["cars"][0]["input"]["throttle"] != 0 or f["cars"][0]["input"]["jump"])
    jump_t = next((f["timestamp_secs"] for f in fr[start:] if f["cars"][0]["input"]["jump"]), None)
    hit = None
    for i in range(start, len(fr)):
        b = fr[i]["ball"]
        h = math.hypot(b["velocity"]["x"], b["velocity"]["y"])
        if h > 20:
            hit = i
            break
    if hit is None:
        print(p, "no hit")
        continue
    a, b = fr[hit - 1], fr[hit]
    dt = b["timestamp_secs"] - a["timestamp_secs"]
    d = math.hypot(b["ball"]["position"]["x"] - a["ball"]["position"]["x"], b["ball"]["position"]["y"] - a["ball"]["position"]["y"])
    hv = math.hypot(b["ball"]["velocity"]["x"], b["ball"]["velocity"]["y"])
    car = b["cars"][0]
    since = (b["timestamp_secs"] - jump_t) * 120 if jump_t is not None else float("nan")
    print(f"{p.split('/')[-1]:38s} t={b['timestamp_secs']:.4f} dt={dt*1000:.2f}ms ballmove={d:.2f} v*dt={hv*dt:.2f} ratio={d/(hv*dt):.2f} "
          f"hitspeed={hv:.0f} carz={car['position']['z']:.1f} since_jump={since:.1f}t (frames hit={hit - 1}..{hit})")

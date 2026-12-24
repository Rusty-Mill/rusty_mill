"""Sub-step contact phase of a car hitting a resting ball (card #208).

    python -I tools/rb_tape_bot/airhit_substep.py <capture.jsonl>...

For the first frame where the ball leaves rest: the ball's move that frame over
(post-hit speed * dt) is r. If the game resolves the hit at the real contact
instant inside the step, r is the fraction of the step after contact, and the
car-to-ball distance at contact Dc = D0 - (1 - r) * |v_car| * dt must be the
same for every hit, ground or air. Prints r, D0 (centre distance the frame
before) and Dc.
"""
import json
import math
import sys


def vec(d):
    return (d["x"], d["y"], d["z"])


def sub(a, b):
    return tuple(x - y for x, y in zip(a, b))


def norm(a):
    return math.sqrt(sum(x * x for x in a))


def horiz(v):
    return math.hypot(v[0], v[1])


for p in sys.argv[1:]:
    fr = [json.loads(l) for l in open(p)]
    hit = None
    for i in range(1, len(fr)):
        bv = vec(fr[i]["ball"]["velocity"])
        pv = vec(fr[i - 1]["ball"]["velocity"])
        if horiz(bv) > 20 and horiz(pv) < 5 and abs(fr[i]["ball"]["position"]["z"] - 93.15) < 8:
            hit = i
            break
    if hit is None:
        print(p.split("/")[-1], "no hit")
        continue
    a, b = fr[hit - 1], fr[hit]
    dt = b["timestamp_secs"] - a["timestamp_secs"]
    bv = vec(b["ball"]["velocity"])
    move = norm(sub(vec(b["ball"]["position"]), vec(a["ball"]["position"])))
    r = move / (norm(bv) * dt)
    cp = vec(a["cars"][0]["position"])
    bp = vec(a["ball"]["position"])
    cv = vec(a["cars"][0]["velocity"])
    d0 = horiz(sub(bp, cp))
    vc = horiz(cv)
    dc = d0 - (1 - r) * vc * dt
    print(f"{p.split('/')[-1]:36s} r={r:.2f} v_car={vc:.0f} D0={d0:.1f} Dc={dc:.1f} carz={cp[2]:.1f} ballz={bp[2]:.1f}")

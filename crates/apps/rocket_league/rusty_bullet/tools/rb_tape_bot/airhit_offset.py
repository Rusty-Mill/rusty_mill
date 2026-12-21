"""Does a small start offset explain the port's second car-ball hit? (card #208)

    python -I tools/rb_tape_bot/airhit_offset.py <rb-verify> [shift_uu ...]

Set JUMP_DELAY=1 to press jump a tick later (the game car leaves the ground a
tick after the port's). Re-runs each airborne probe in the port with the car's start moved back by
`shift_uu` along its travel (+y) and scores it against the committed fixture.
Prints the car's along-track lead before the hit (port minus game) and the
ball error. A shift over 5 uu is outside rb-verify's start match radius.
"""
import json
import pathlib
import re
import subprocess
import sys
import tempfile

BOT = pathlib.Path(__file__).resolve().parent
NAMES = ["800", "1400", "2000", "1400_off", "1400_lead2", "1400_lead4"]
ROW = re.compile(r"^\s*(\d+)\s+[\d.]+\s+[\d.]+\s+[\d.]+\s+\(([^)]*)\)\s+\(([^)]*)\)\s+([\d.]+)")

rv = sys.argv[1]
delay = int(__import__("os").environ.get("JUMP_DELAY", "0"))  # ticks the jump press is delayed
shifts = [float(a) for a in sys.argv[2:]] or [0.0, 1.0, 1.7, 2.5, 3.5, 4.5]
for n in NAMES:
    name = f"probe_airhit_{n}"
    base = json.loads((BOT / "experiments" / f"{name}.json").read_text())
    for shift in shifts:
        sc = json.loads(json.dumps(base))
        sc["car"]["location"][1] -= shift
        sc["steps"][0]["ticks"] += delay
        sc["steps"][-1]["ticks"] -= delay
        with tempfile.TemporaryDirectory() as d:
            p = pathlib.Path(d) / "s.json"
            p.write_text(json.dumps(sc))
            run = subprocess.run([rv, "--scenario", str(p), "--against", str(BOT / "fixtures" / f"{name}.jsonl"), "1"],
                                 capture_output=True, text=True)
        rows = [m for m in map(ROW.match, run.stdout.splitlines()) if m]
        if not rows:
            print(name, shift, "no rows:", run.stderr.strip()[:200])
            continue
        lead = {int(m[1]): float(m[3].split(",")[1]) - float(m[2].split(",")[1]) for m in rows}
        ball = [float(m[4]) for m in rows]
        zerr = {int(m[1]): float(m[3].split(",")[2]) - float(m[2].split(",")[2]) for m in rows}
        print(f"{name:24s} shift={shift:4.1f} lead@60={lead.get(60, float('nan')):5.1f} "
              f"ball mean={sum(ball) / len(ball):6.1f} max={max(ball):6.1f} at_t130={ball[130]:6.1f} carz_err@112={zerr.get(112, float('nan')):5.1f}")

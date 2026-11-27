"""Checks a moved camera from the clock's per-frame camera log (SRL_CLOCK_CAMERA_LOG,
docs/camera.md): do the followed player (the anchor) and the placed camera move
smoothly within each video frame's shutter, and does each video frame carry on
from the one before?

Usage: .venv/bin/python -I measure/camera_smooth.py <log> [<log> ...] [--upto <video seconds>]

Per log and for both: frames, speed between neighbouring blended frames
(median, max), the largest change of that speed from one frame to the next, and
how far the first frame of each video frame lands off a straight line from the
last two of the one before (median, 99%, max units). A one-frame jump shows as
a large max in the last two.
"""
import sys

import numpy as np

args = sys.argv[1:]
upto = 1e9
if "--upto" in args:
    i = args.index("--upto")
    upto = float(args[i + 1])
    del args[i : i + 2]
for p in args:
    a = np.loadtxt(p, ndmin=2)
    a = a[a[:, 1] <= upto]
    t = a[:, 1]
    dt = np.diff(t)
    step = np.median(dt)
    for name, x in (("player", a[:, 2:5]), ("camera", a[:, 5:8])):
        d = np.diff(x, axis=0)
        one = np.abs(dt - step) < step * 0.01  # neighbouring blended frames
        v = np.linalg.norm(d[one], axis=1) / step
        err = []
        for g in np.where(~one)[0]:  # across the long (skipped) frame
            if g >= 1 and g + 1 < len(x):
                vel = (x[g] - x[g - 1]) / step
                err.append(np.linalg.norm(x[g + 1] - (x[g] + vel * (t[g + 1] - t[g]))))
        err = np.array(err) if err else np.zeros(1)
        print(
            f"{p.split('/')[-1]:28s} {name:6s} {len(t)} frames, speed median {np.median(v):6.0f} max {v.max():6.0f} u/s;"
            f" largest frame-to-frame speed change {np.abs(np.diff(v)).max():6.0f} u/s; next video frame off a straight"
            f" line: median {np.median(err):.2f}, 99% {np.percentile(err, 99):.2f}, max {err.max():.2f} units"
        )

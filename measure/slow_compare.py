"""Checks slow motion (docs/camera.md): where the followed player is drawn in a
slowed render against a normal-speed render of the same clip, at the same game
time, from both renders' camera logs (SRL_CLOCK_CAMERA_LOG; the camera anchored
to the player's entity), and whether the slowed one moves every frame (no
stepping from tick to tick).

Usage: .venv/bin/python -I measure/slow_compare.py <normal log> <slow log> <speed> <slow video seconds>

<speed>: the slowed render's constant speed (0.25); only its first <slow video
seconds> (the recorded part) are compared.
"""
import sys

import numpy as np

n = np.loadtxt(sys.argv[1])
s = np.loadtxt(sys.argv[2])
k, length = float(sys.argv[3]), float(sys.argv[4])
n = n[n[:, 1] <= length * k]
s = s[s[:, 1] <= length]
tn, an, ts, a_s = n[:, 1], n[:, 2:5], s[:, 1], s[:, 2:5]
m = ts * k <= tn.max()
ref = np.stack([np.interp(ts[m] * k, tn, an[:, i]) for i in range(3)], 1)
d = np.linalg.norm(a_s[m] - ref, axis=1)
print(f"frames: normal {len(tn)} (to {tn.max():.3f} s), slow {len(ts)} (to {ts.max():.3f} s)")
print(f"slow against normal at the same game time: median {np.median(d):.3f}, 99% {np.percentile(d, 99):.3f}, max {d.max():.3f} units")
for name, t, a in (("normal", tn, an), ("slow", ts, a_s)):
    dt = np.diff(t)
    v = np.linalg.norm(np.diff(a, axis=0), axis=1)
    one = dt < np.median(dt) * 1.5
    sp = v[one] / dt[one]
    print(f"{name}: speed median {np.median(sp):.0f} u/s (video time), frames not moving {(v[one] < 1e-4).sum()} of {one.sum()}")

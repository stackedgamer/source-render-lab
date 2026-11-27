"""Checks a rendered demo's picture against the camera the demo recorded.

Usage: .venv/bin/python -I measure/demo_lag.py <demo.dem> <video> <start tick> [fps]
                                             [--views views.tsv]

--views: check against another recorded view instead of the demo's own camera,
e.g. a SourceTV player's (srl-render demo-players <demo> --views <entity> <file>).

<start tick> is the demo tick the render started on (the job's start).
Demo tick t belongs at (t - start) / tickrate seconds into the video.

How: the picture's sideways shift from one video frame to the next (phase
correlation on the middle band of the image, to a tenth of a pixel) is compared
with how far the recorded view turned left or right over the same frame.

- Lag: the shift is correlated with the recorded turn for every candidate lag;
  the best is how far the picture runs behind the demo's camera. Also per 20 s
  window, to see drift.
- Smoothness: at the best lag, how closely each frame's shift follows the
  recorded turn. Uneven playback (jank) shows as frames that move too far or not
  far enough: the residual, and the frames where it's largest. Moving forward
  also shifts the picture (parallax), so the residual is never zero; compare it
  between renders, not against zero.
"""

import os
import struct
import subprocess
import sys
import tempfile

import numpy as np

SRL_RENDER = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "target", "release", "srl-render")

args = sys.argv[1:]
views_tsv = None
if "--views" in args:
    i = args.index("--views")
    views_tsv = args[i + 1]
    del args[i:i + 2]
demo_path, video_path = args[0:2]
start = int(args[2])
fps = float(args[3]) if len(args) > 3 else 60.0

with open(demo_path, "rb") as f:
    seconds, ticks = struct.unpack_from("<fi", f.read(1064), 1056)
if not views_tsv:
    # The demo's own camera, written by srl-render demo-info --views.
    views_tsv = os.path.join(tempfile.mkdtemp(), "views.tsv")
    subprocess.run([SRL_RENDER, "demo-info", demo_path, "--views", views_tsv], check=True, capture_output=True)
v = {}
for line in open(views_tsv):
    c = line.split("\t")
    v[int(c[0])] = (tuple(map(float, c[1:4])), tuple(map(float, c[4:7])))
rate = round(ticks / seconds, 3)
ticks = np.array(sorted(v), float)
yaw = np.degrees(np.unwrap(np.radians([v[t][1][1] for t in sorted(v)])))
pitch = np.array([v[t][1][0] for t in sorted(v)])

BW, BH = 480, 270
win = np.hanning(BH // 3)[:, None] * np.hanning(BW)[None, :]


def subpixel(c, i):
    a, b, d = c[(i - 1) % len(c)], c[i], c[(i + 1) % len(c)]
    den = a - 2 * b + d
    return i + (0.5 * (a - d) / den if den else 0.0)


# One frame at a time, keeping only the previous frame's spectrum (a whole
# video doesn't fit in memory).
proc = subprocess.Popen(["ffmpeg", "-v", "error", "-i", video_path, "-fps_mode", "passthrough",
                         "-vf", f"scale={BW}:{BH},format=gray", "-f", "rawvideo", "-"], stdout=subprocess.PIPE)
shifts = [0.0]
prev = None
while True:
    buf = proc.stdout.read(BW * BH)
    if len(buf) < BW * BH:
        break
    band = np.frombuffer(buf, np.uint8).reshape(BH, BW)[BH // 3: BH // 3 + BH // 3].astype(np.float32)
    spec = np.fft.fft2(band * win)
    if prev is not None:
        r = spec * np.conj(prev)
        r /= np.abs(r) + 1e-9
        col = np.fft.ifft2(r).real.sum(axis=0)
        px = subpixel(col, int(np.argmax(col)))
        shifts.append(px - BW if px > BW / 2 else px)
    prev = spec
proc.wait()
shift = np.array(shifts)
n = len(shift)


def turn(lag_s, idx):
    """Recorded yaw change over video frames idx (from frame idx-1), lag_s later."""
    t1 = start + (idx / fps - lag_s) * rate
    t0 = start + ((idx - 1) / fps - lag_s) * rate
    return np.interp(t1, ticks, yaw) - np.interp(t0, ticks, yaw), \
        np.interp(t1, ticks, pitch) - np.interp(t0, ticks, pitch)


def best_lag(idx):
    best = None
    for ms in range(-200, 201, 2):
        d, _ = turn(ms / 1000.0, idx)
        c = np.corrcoef(d, shift[idx])[0, 1]
        if best is None or c > best[0]:
            best = (c, ms)
    return best


idx = np.arange(2, n)
c, ms = best_lag(idx)
c0 = np.corrcoef(turn(0.0, idx)[0], shift[idx])[0, 1]
print(f"picture: {n} frames; best match {ms} ms behind the demo's camera (correlation {c:.3f}; at 0 ms {c0:.3f})")
w = int(20 * fps)
if n >= 2 * w:
    parts = []
    for a in range(0, n - w + 1, w):
        cc, mm = best_lag(np.arange(max(a, 2), a + w))
        parts.append(f"{a // int(fps)}-{(a + w) // int(fps)}s: {mm} ms ({cc:.2f})")
    print("  by window: " + ", ".join(parts))

# Smoothness at the best lag: frames turning clearly, with little pitch change.
d, dp = turn(ms / 1000.0, idx)
use = (np.abs(d) > 0.3) & (np.abs(d) < 20) & (np.abs(dp) < 0.5)
x, y = d[use], shift[idx][use]
scale = float(np.dot(x, y) / np.dot(x, x))
res = y - scale * x
print(f"smoothness: {use.sum()} turning frames; {abs(scale):.2f} px per degree; residual median "
      f"{np.median(np.abs(res)):.2f} px, 95th percentile {np.percentile(np.abs(res), 95):.2f} px, "
      f"max {np.abs(res).max():.2f} px (picture {BW} px wide); off by over a third of the turn: "
      f"{int((np.abs(res) > np.abs(scale * x) / 3).sum())} frames")
order = np.argsort(-np.abs(res))[:8]
frames = idx[use]
print("  largest (frame: expected px, picture px): " +
      ", ".join(f"{frames[j]}: {scale * x[j]:.1f}, {y[j]:.1f}" for j in order))

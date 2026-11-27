"""Compares the camera of two renders frame by frame, from their srlprobe logs
(one `setpos ...;setang ...` line a video frame, docs/demos.md "Checking the
camera frame by frame"): fits the time offset between them, then says how far
apart the eye and the aim are at each frame.

Usage: .venv/bin/python -I measure/probe_compare.py <a.log> <b.log> [--fps 60] [--teleport 64] [--path]

The offset is fitted in steps of a tenth of a frame (b shifted against a, by
linear interpolation), minimising the median eye distance. Frames where either
side moves more than --teleport units in a frame (a map teleporter) are left out.

The probe misses a frame now and then (a key press the game didn't take), which
shifts every later line: --path compares by place instead of by frame, each of
a's eyes against the nearest point on b's path (its aim there), so missed lines
and time offsets don't count; the time between them isn't measured then.
"""
import re
import sys

import numpy as np

LINE = re.compile(r"setpos (\S+) (\S+) (\S+);setang (\S+) (\S+)")


def read(path):
    rows = []
    with open(path, errors="replace") as f:
        for line in f:
            m = LINE.search(line)
            if m:
                rows.append([float(v) for v in m.groups()])
    return np.array(rows)


def at(a, t):
    """a's rows at fractional frame times t (linear; yaw the short way round)."""
    i = np.clip(np.floor(t).astype(int), 0, len(a) - 2)
    k = (t - i)[:, None]
    lo, hi = a[i], a[i + 1]
    d = hi - lo
    d[:, 4] = (d[:, 4] + 180) % 360 - 180
    return lo + d * k


def by_path(a, b, teleport):
    """Each of a's frames against the nearest point on b's path (segments shorter than teleport)."""
    p, q = b[:-1], b[1:]
    seg = q[:, :3] - p[:, :3]
    keep = np.linalg.norm(seg, axis=1) <= teleport
    p, q, seg = p[keep], q[keep], seg[keep]
    ll = np.maximum((seg**2).sum(1), 1e-9)
    rows = []
    for x in a:
        k = np.clip(((x[:3] - p[:, :3]) * seg).sum(1) / ll, 0, 1)
        near = p[:, :3] + seg * k[:, None]
        d = np.linalg.norm(near - x[:3], axis=1)
        j = np.argmin(d)
        dy = (q[j, 4] - p[j, 4] + 180) % 360 - 180
        ang = (p[j, 3] + (q[j, 3] - p[j, 3]) * k[j], p[j, 4] + dy * k[j])
        rows.append((d[j], abs(x[3] - ang[0]), abs((x[4] - ang[1] + 180) % 360 - 180)))
    return np.array(rows)


def main():
    args = sys.argv[1:]
    fps, teleport = 60.0, 64.0
    for flag in ("--fps", "--teleport"):
        if flag in args:
            i = args.index(flag)
            value = float(args[i + 1])
            del args[i : i + 2]
            if flag == "--fps":
                fps = value
            else:
                teleport = value
    path = "--path" in args
    if path:
        args.remove("--path")
    a, b = read(args[0]), read(args[1])
    n = min(len(a), len(b))
    print(f"{len(a)} and {len(b)} frames")
    q = lambda x: f"median {np.median(x):.2f}, 95% {np.percentile(x, 95):.2f}, max {x.max():.2f}"
    if path:
        r = by_path(a, b, teleport)
        print(f"by place, each of a's frames against b's path: eye off it (units) {q(r[:, 0])}")
        print(f"pitch apart (degrees): {q(r[:, 1])}")
        print(f"yaw apart (degrees): {q(r[:, 2])}")
        return
    best = None
    for off in np.arange(-30, 30.01, 0.1):
        t = np.arange(n) + off
        ok = (t >= 0) & (t <= len(b) - 1)
        if ok.sum() < n * 0.6:
            continue
        d = np.linalg.norm(a[:n][ok, :3] - at(b, t[ok])[:, :3], axis=1)
        med = np.median(d)
        if best is None or med < best[0]:
            best = (med, off)
    off = best[1]
    t = np.arange(n) + off
    ok = (t >= 0) & (t <= len(b) - 1)
    bb = at(b, t[ok])
    aa = a[:n][ok]
    jumps = np.zeros(len(aa), bool)
    for x in (aa, bb):
        step = np.r_[0, np.linalg.norm(np.diff(x[:, :3], axis=0), axis=1)]
        jumps |= step > teleport
        jumps |= np.r_[step[1:], 0] > teleport
    aa, bb = aa[~jumps], bb[~jumps]
    d = np.linalg.norm(aa[:, :3] - bb[:, :3], axis=1)
    pitch = np.abs(aa[:, 3] - bb[:, 3])
    yaw = np.abs((aa[:, 4] - bb[:, 4] + 180) % 360 - 180)
    print(f"b runs {off:+.1f} frames ({off / fps * 1000:+.0f} ms) against a; {len(d)} frames compared, {jumps.sum()} near teleports left out")
    print(f"eye apart (units): {q(d)}")
    print(f"pitch apart (degrees): {q(pitch)}")
    print(f"yaw apart (degrees): {q(yaw)}")
    speed = np.median(np.linalg.norm(np.diff(aa[:, :3], axis=0), axis=1)) * fps
    print(f"(a moves about {speed:.0f} u/s)")


main()

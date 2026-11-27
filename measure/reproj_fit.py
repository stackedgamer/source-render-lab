"""Reprojection test, step 1: how the rendered camera follows the replay.

Usage: .venv/bin/python measure/reproj_fit.py <replay> <sub-frame video> <start tick> [frames (768)] [rate (3840)] [skip (0)]

The video holds every game frame (rate per second of game time) from the frame
playback started on <start tick>. For each pair of consecutive frames the shift
of the picture's centre is measured (phase correlation) and turned into a turn
of the camera. That is compared with the replay's angles for a range of lags,
with and without the 11-bit rounding the game sends eye angles with.
"""

import struct
import subprocess
import sys

import cv2
import numpy as np

W, H, F = 1920, 1080, 720.0
C = 384  # centre crop


def load_replay(path):
    b = open(path, "rb").read()
    first = b.index(b"\n") + 1
    end = b.index(b"\0", first)
    o = end + 3
    pre, run = struct.unpack_from("<II", b, o)
    post, tickrate = struct.unpack_from("<If", b, o + 16)
    o += 36
    total = pre + run + post
    a = np.array([struct.unpack_from("<5f", b, o + i * 40) for i in range(total)])
    yaw = np.degrees(np.unwrap(np.radians(a[:, 4])))
    return a[:, 0:3], a[:, 3], yaw, tickrate


def quant(a):
    """The angle as sent in 11 bits (SendPropAngle: truncated)."""
    return np.floor((a % 360.0) * (2048 / 360.0)) * (360.0 / 2048)


def view_at(pitch, yaw, x):
    i = np.clip(np.floor(x).astype(int), 0, len(pitch) - 2)
    f = x - i
    dy = (yaw[i + 1] - yaw[i] + 180.0) % 360.0 - 180.0
    return pitch[i] + (pitch[i + 1] - pitch[i]) * f, yaw[i] + dy * f


if __name__ == "__main__":
    replay_path, video_path, start = sys.argv[1], sys.argv[2], int(sys.argv[3])
    count = int(sys.argv[4]) if len(sys.argv) > 4 else 768
    rate = float(sys.argv[5]) if len(sys.argv) > 5 else 3840.0
    skip = int(sys.argv[6]) if len(sys.argv) > 6 else 0  # leading frames to leave out
    pos, pitch, yaw, tickrate = load_replay(replay_path)
    p = subprocess.Popen(
        ["ffmpeg", "-v", "fatal", "-i", video_path, "-fps_mode", "passthrough", "-frames:v", str(count), "-vf",
         f"crop={C}:{C},format=gray", "-f", "rawvideo", "-"], stdout=subprocess.PIPE)
    raw = p.stdout.read()
    n = len(raw) // (C * C)
    frames = np.frombuffer(raw, np.uint8).reshape(n, C, C).astype(np.float32)[skip:]
    n -= skip
    win = cv2.createHanningWindow((C, C), cv2.CV_32F)
    shift = np.array([cv2.phaseCorrelate(frames[k], frames[k + 1], win)[0] for k in range(n - 1)])
    # Picture content moving right (+x) = camera turning left (+yaw);
    # moving down (+y) = camera pitching up (-pitch).
    myaw = np.degrees(np.arctan(shift[:, 0] / F))
    mpitch = -np.degrees(np.arctan(shift[:, 1] / F))
    print(f"{n} frames; measured turn per frame: yaw mean {myaw.mean():+.4f} deg (sd {myaw.std():.4f}), "
          f"pitch mean {mpitch.mean():+.4f} (sd {mpitch.std():.4f})")

    g = np.arange(n) + skip
    best = None
    for name, pq, yq in (("exact", pitch, yaw), ("11-bit", quant(pitch), np.degrees(np.unwrap(np.radians(quant(yaw)))))):
        for lag in np.arange(0.0, 14.0, 0.02):  # in ticks
            x = start + g / rate * tickrate - lag
            pp, yy = view_at(pq, yq, x)
            err = np.sqrt(np.mean((np.diff(yy) - myaw) ** 2 + (np.diff(pp) - mpitch) ** 2))
            if best is None or err < best[0]:
                best = (err, name, lag)
        x = start + g / rate * tickrate
        print(f"{name}: best so far lag {best[2]:.2f} ticks ({best[2] / tickrate * 1000:.1f} ms), rms error {best[0]:.5f} deg per frame"
              if best[1] == name else f"{name}: no better")
    err, name, lag = best
    x = start + g / rate * tickrate - lag
    pq, yq = (pitch, yaw) if name == "exact" else (quant(pitch), np.degrees(np.unwrap(np.radians(quant(yaw)))))
    pp, yy = view_at(pq, yq, x)
    print(f"best: {name}, lag {lag:.2f} ticks; predicted yaw turn mean {np.diff(yy).mean():+.4f}")
    print("frame  tickpos  measured-yaw predicted-yaw  measured-pitch predicted-pitch (deg per frame)")
    for k in range(0, min(n - 1, 120), 3):
        print(f"{k + skip:5d} {x[k]:8.3f}  {myaw[k]:+.4f} {np.diff(yy)[k]:+.4f}   {mpitch[k]:+.4f} {np.diff(pp)[k]:+.4f}")

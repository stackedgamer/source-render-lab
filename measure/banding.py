"""Shows banding: the same frame of two videos (8-bit and 10-bit), a part of it
stretched in contrast so the steps between levels show on any screen.

Usage: .venv/bin/python -I measure/banding.py <a.mkv> <b.mkv> <frame> <x> <y> <w> <h> <out prefix>
           [--labels "8-bit" "10-bit"] [--gain 6]

Writes <out prefix>_full.png (both frames, a above b, the part outlined),
<out prefix>_zoom.png (the part from both, side by side, its brightness range
stretched `gain` times about its middle) and <out prefix>_a.png / _b.png (the
frames as 16-bit PNGs). Prints how many distinct brightness levels the part
has in each (more: finer steps, less banding).
"""

import argparse
import subprocess

import cv2
import numpy as np


def frame(path, n):
    """Frame n (counted from 0) as 16-bit RGB and its luma as the file has it, 0-1."""
    def read(fmt, channels):
        probe = subprocess.run(["ffprobe", "-v", "error", "-select_streams", "v:0", "-show_entries",
                                "stream=width,height", "-of", "csv=p=0", path],
                               capture_output=True, text=True, check=True).stdout
        w, h = map(int, probe.strip().split(","))
        raw = subprocess.run(["ffmpeg", "-v", "error", "-i", path, "-fps_mode", "passthrough", "-vf",
                              f"select=eq(n\\,{n})", "-frames:v", "1", "-f", "rawvideo", "-pix_fmt", fmt, "-"],
                             capture_output=True, check=True).stdout
        return np.frombuffer(raw, np.uint16)[:w * h * channels].reshape(h, w, channels)
    return read("rgb48le", 3), read("gray16le", 1)[..., 0]


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("a")
    ap.add_argument("b")
    ap.add_argument("frame", type=int)
    ap.add_argument("x", type=int)
    ap.add_argument("y", type=int)
    ap.add_argument("w", type=int)
    ap.add_argument("h", type=int)
    ap.add_argument("out")
    ap.add_argument("--labels", nargs=2, default=["8-bit", "10-bit"])
    ap.add_argument("--gain", type=float, default=6.0)
    o = ap.parse_args()
    shots = [frame(p, o.frame) for p in (o.a, o.b)]
    part = (slice(o.y, o.y + o.h), slice(o.x, o.x + o.w))
    for (rgb, luma), label, side in zip(shots, o.labels, "ab"):
        levels = len(np.unique(luma[part]))
        print(f"{label}: {levels} brightness levels in the part")
        cv2.imwrite(f"{o.out}_{side}.png", np.ascontiguousarray(rgb[..., ::-1]))
    # One stretch for both, about the middle of a's part, so they compare.
    mid = np.median(shots[0][0][part].astype(np.float64))
    zooms = []
    for (rgb, _), label in zip(shots, o.labels):
        p = (rgb[part].astype(np.float64) - mid) * o.gain + 32768
        p = np.clip(p / 257, 0, 255).astype(np.uint8)[..., ::-1]
        p = cv2.resize(p, (p.shape[1] * 2, p.shape[0] * 2), interpolation=cv2.INTER_NEAREST)
        cv2.putText(p, f"{label}, contrast x{o.gain:g}", (12, 36), cv2.FONT_HERSHEY_SIMPLEX, 1.0, (0, 0, 0), 5)
        cv2.putText(p, f"{label}, contrast x{o.gain:g}", (12, 36), cv2.FONT_HERSHEY_SIMPLEX, 1.0, (255, 255, 255), 2)
        zooms.append(p)
    cv2.imwrite(f"{o.out}_zoom.png", np.hstack([zooms[0], np.full((zooms[0].shape[0], 8, 3), 255, np.uint8), zooms[1]]))
    full = []
    for (rgb, _), label in zip(shots, o.labels):
        f = (rgb // 257).astype(np.uint8)[..., ::-1].copy()
        cv2.rectangle(f, (o.x, o.y), (o.x + o.w, o.y + o.h), (0, 255, 255), 2)
        cv2.putText(f, label, (20, 50), cv2.FONT_HERSHEY_SIMPLEX, 1.5, (255, 255, 255), 3)
        full.append(f)
    cv2.imwrite(f"{o.out}_full.png", np.vstack(full))


if __name__ == "__main__":
    main()

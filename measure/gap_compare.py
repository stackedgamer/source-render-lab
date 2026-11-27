#!/usr/bin/env python3
"""Motion blur's gap fill (docs/capture.md): how much stepping a render has, against a denser reference.

Usage: gap_compare.py <reference> <video> [<video> ...] [--still N out.png]

The reference is the same moment rendered with 4x the blur samples
(`blur_samples` 256): its copies are 4x closer, so it is close to a continuous
streak. Each video's distance from it, measured on pixels that move (where
the reference differs from the frame before), is mostly stepping: the
separate copies a fast turn leaves. Prints per video the RMS difference in
8-bit levels over moving pixels, all frames and the busiest tenth, and the
busiest frame. --still N writes frame N of every input side by side, a
crop of the picture's right third (where a turn moves most), scaled 2x.
Frames are paired by order (decoded with -fps_mode passthrough).
"""

import subprocess
import sys

import numpy as np


def frames(path, w, h):
    cmd = ["ffmpeg", "-v", "error", "-i", path, "-fps_mode", "passthrough", "-f", "rawvideo", "-pix_fmt", "gray", "-"]
    p = subprocess.Popen(cmd, stdout=subprocess.PIPE)
    n = w * h
    while True:
        b = p.stdout.read(n)
        if len(b) < n:
            break
        yield np.frombuffer(b, np.uint8).reshape(h, w).astype(np.float32)
    p.wait()


def size(path):
    out = subprocess.check_output(
        ["ffprobe", "-v", "error", "-select_streams", "v:0", "-show_entries", "stream=width,height", "-of", "csv=p=0", path]
    )
    w, h = out.decode().strip().split(",")[:2]
    return int(w), int(h)


def still(paths, n, out):
    """Frame n of each input, the right third, side by side at 2x (PNG)."""
    w, h = size(paths[0])
    x0, cw, ch = w * 2 // 3, w // 3, h // 2
    crop = f"crop={cw}:{ch}:{x0}:{h // 4},scale={cw * 2}:{ch * 2}:flags=neighbor"
    inputs = []
    for p in paths:
        inputs += ["-i", p]
    chains = ";".join(f"[{i}:v]select=eq(n\\,{n}),{crop}[v{i}]" for i in range(len(paths)))
    stack = "".join(f"[v{i}]" for i in range(len(paths)))
    graph = f"{chains};{stack}vstack=inputs={len(paths)}" if len(paths) > 1 else chains.replace("[v0]", "")
    subprocess.check_call(["ffmpeg", "-v", "error", "-y", *inputs, "-filter_complex", graph, "-frames:v", "1", out])


def main():
    args = sys.argv[1:]
    still_at = None
    if "--still" in args:
        i = args.index("--still")
        still_at = (int(args[i + 1]), args[i + 2])
        del args[i : i + 3]
    ref, videos = args[0], args[1:]
    w, h = size(ref)
    gens = [frames(v, w, h) for v in videos]
    per = [[] for _ in videos]
    busy = []
    prev = None
    for r in frames(ref, w, h):
        cur = [next(g, None) for g in gens]
        if any(c is None for c in cur):
            break
        if prev is None:
            prev = r
            for k in range(len(videos)):
                per[k].append(None)
            busy.append(0.0)
            continue
        moving = np.abs(r - prev) > 4.0
        prev = r
        busy.append(float(moving.mean()))
        for k, c in enumerate(cur):
            per[k].append(float(np.sqrt(((c - r)[moving] ** 2).mean())) if moving.any() else 0.0)
    order = sorted(range(1, len(busy)), key=lambda i: -busy[i])
    top = order[: max(1, len(order) // 10)]
    print(f"reference {ref}: {len(busy)} frames, busiest frame {order[0]} ({busy[order[0]] * 100:.0f}% of pixels moving)")
    for k, v in enumerate(videos):
        allf = [e for e in per[k][1:]]
        print(
            f"  {v}: RMS {np.mean(allf):.2f} levels over moving pixels, busiest tenth {np.mean([per[k][i] for i in top]):.2f}, "
            f"busiest frame {per[k][order[0]]:.2f}"
        )
    if still_at:
        still([ref] + videos, *still_at)


if __name__ == "__main__":
    main()

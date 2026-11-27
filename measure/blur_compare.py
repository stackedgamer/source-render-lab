"""Compares motion blur with different numbers of blended frames.

Usage: .venv/bin/python -I measure/blur_compare.py <ref.ll.mkv> <a.ll.mkv> <b.ll.mkv> <out prefix>
           [--labels "32 frames (reference)" "16 frames" "8 frames"] [--gain 8]

The three files are lossless renders of the same piece of a replay that differ
only in SRL_CAPTURE_BLUR_MULT (same exposure). Prints each one's PSNR against the
reference per video frame (mean / lowest), then writes, for the patch and frame
where <a> is furthest from the reference:

  <out prefix>_zoom.png    the patch from all three, 2x enlarged, and the
                           difference between <a> and the reference x gain
  <out prefix>_compare.mkv the same patch over the whole clip
"""

import argparse
import subprocess

import cv2
import numpy as np

ap = argparse.ArgumentParser()
ap.add_argument("ref")
ap.add_argument("a")
ap.add_argument("b")
ap.add_argument("out")
ap.add_argument("--labels", nargs=3, default=["32 frames (reference)", "16 frames", "8 frames"])
ap.add_argument("--gain", type=float, default=8.0)
args = ap.parse_args()

W, H = 1920, 1080
PW, PH = 480, 270  # patch, shown 2x


def frames(path):
    raw = subprocess.run(["ffmpeg", "-v", "error", "-i", path, "-fps_mode", "passthrough",
                          "-f", "rawvideo", "-pix_fmt", "bgr24", "-"], capture_output=True, check=True).stdout
    return np.frombuffer(raw, np.uint8).reshape(-1, H, W, 3)


ref, a, b = frames(args.ref), frames(args.a), frames(args.b)
n = min(len(ref), len(a), len(b))
ref, a, b = ref[:n], a[:n], b[:n]


def psnr(x, y):
    mse = ((x.astype(np.float32) - y.astype(np.float32)) ** 2).mean()
    return 99.0 if mse == 0 else 10 * np.log10(255.0 ** 2 / mse)


for label, clip in ((args.labels[1], a), (args.labels[2], b)):
    p = [psnr(clip[i], ref[i]) for i in range(n)]
    print(f"{label} vs {args.labels[0]}: {np.mean(p):.1f} / {np.min(p):.1f} dB over {n} frames")

# The frame and patch where <a> is furthest from the reference.
best = (-1.0, 0, 0, 0)
for i in range(n):
    d = np.abs(a[i].astype(np.int16) - ref[i].astype(np.int16)).sum(axis=2).astype(np.float32)
    tiles = cv2.blur(d, (PW, PH))
    y, x = np.unravel_index(np.argmax(tiles[PH // 2:H - PH // 2, PW // 2:W - PW // 2]), (H - PH, W - PW))
    v = tiles[y + PH // 2, x + PW // 2]
    if v > best[0]:
        best = (v, i, x, y)
_, fi, px, py = best
print(f"largest difference: frame {fi}, patch at {px},{py} ({PW}x{PH})")


def panel(img, text):
    p = cv2.resize(img[py:py + PH, px:px + PW], (PW * 2, PH * 2), interpolation=cv2.INTER_NEAREST)
    cv2.rectangle(p, (0, 0), (len(text) * 15 + 20, 40), (0, 0, 0), -1)
    cv2.putText(p, text, (10, 29), cv2.FONT_HERSHEY_SIMPLEX, 0.8, (255, 255, 255), 2, cv2.LINE_AA)
    return p


def grid(i):
    diff = np.clip(np.abs(a[i].astype(np.float32) - ref[i].astype(np.float32)) * args.gain, 0, 255).astype(np.uint8)
    top = np.hstack([panel(ref[i], args.labels[0]), panel(a[i], args.labels[1])])
    bottom = np.hstack([panel(b[i], args.labels[2]),
                        panel(diff, f"{args.labels[1]} vs reference, x{args.gain:g}")])
    return np.vstack([top, bottom])


cv2.imwrite(f"{args.out}_zoom.png", grid(fi))
enc = subprocess.Popen(["ffmpeg", "-v", "error", "-y", "-f", "rawvideo", "-pix_fmt", "bgr24", "-video_size", f"{W}x{H}",
                        "-framerate", "60", "-i", "-", "-c:v", "libx264", "-crf", "12", "-pix_fmt", "yuv420p",
                        f"{args.out}_compare.mkv"], stdin=subprocess.PIPE)
for i in range(n):
    enc.stdin.write(grid(i).tobytes())
enc.stdin.close()
enc.wait()
print(f"wrote {args.out}_zoom.png and {args.out}_compare.mkv")

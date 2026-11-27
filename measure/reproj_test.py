"""Reprojection test, step 2: build the clips and measure them.

Usage: .venv/bin/python measure/reproj_test.py <replay> <sub-frame video> <start tick> <out prefix>
           [--lag 7.0] [--f 720] [--frames N] [--novideo]

The video holds every game frame of a render at 3840 game frames per second
(64 per 60 fps video frame), lossless. From the same frames this builds, per
video frame, with the shutter open for the first 32 of the 64:

  ref32     all 32 real frames averaged: the true 32-sample blur
  realR     only R real frames (R = 16, 8, 4), evenly spread: what a render
            with fewer samples gives
  reprojR   the same R real frames, each also turned on the GPU's behalf to
            the camera angles of the sample times around it (from the replay),
            so 32 samples are averaged again

and prints how far each is from ref32 (PSNR on the 8-bit picture). Blending is
in linear light, as in the capture layer.
"""

import argparse
import subprocess
import sys

import cv2
import numpy as np

sys.path.insert(0, __file__.rsplit("/", 1)[0])
from reproj_fit import load_replay, view_at  # noqa: E402

ap = argparse.ArgumentParser()
ap.add_argument("replay")
ap.add_argument("video")
ap.add_argument("start", type=int)
ap.add_argument("out")
ap.add_argument("--lag", type=float, default=7.0, help="ticks the picture runs behind the replay")
ap.add_argument("--f", type=float, default=720.0, help="focal length in pixels")
ap.add_argument("--frames", type=int, default=0, help="video frames to do (0: all)")
ap.add_argument("--first", type=int, default=0, help="first video frame")
ap.add_argument("--novideo", action="store_true")
args = ap.parse_args()

W, H, RATE, PER, OPEN = 1920, 1080, 3840.0, 64, 32
pos, pitch, yaw, tickrate = load_replay(args.replay)
K = np.array([[args.f, 0, (W - 1) / 2], [0, args.f, (H - 1) / 2], [0, 0, 1]])
Kinv = np.linalg.inv(K)

c = np.arange(256) / 255.0
TO_LINEAR = np.where(c <= 0.04045, c / 12.92, ((c + 0.055) / 1.055) ** 2.4).astype(np.float32)


def to_srgb(lin):
    lin = np.clip(lin, 0.0, 1.0)
    out = np.where(lin <= 0.0031308, lin * 12.92, 1.055 * np.power(lin, 1 / 2.4) - 0.055)
    return np.clip(out * 255.0 + 0.5, 0, 255).astype(np.uint8)


def camera(g):
    """World-to-camera rotation (rows: right, down, forward) of game frame g."""
    p, y = view_at(pitch, yaw, np.array([args.start + g / RATE * tickrate - args.lag]))
    p, y = np.radians(p[0]), np.radians(y[0])
    sp, cp, sy, cy = np.sin(p), np.cos(p), np.sin(y), np.cos(y)
    forward = np.array([cp * cy, cp * sy, -sp])
    right = np.array([sy, -cy, 0.0])
    up = np.array([sp * cy, sp * sy, cp])
    return np.stack([right, -up, forward])


def turned(src_lin, g_src, g_dst):
    """The real frame g_src as the camera of game frame g_dst would see it."""
    if g_src == g_dst:
        return src_lin
    h = K @ camera(g_src) @ camera(g_dst).T @ Kinv  # target pixel -> source pixel
    return cv2.warpPerspective(src_lin, h, (W, H), flags=cv2.INTER_LINEAR | cv2.WARP_INVERSE_MAP,
                               borderMode=cv2.BORDER_REPLICATE)


def psnr(a, b):
    mse = np.mean((a.astype(np.float32) - b.astype(np.float32)) ** 2)
    return 99.0 if mse == 0 else 10 * np.log10(255.0 ** 2 / mse)


reader = subprocess.Popen(
    ["ffmpeg", "-v", "fatal", "-i", args.video, "-fps_mode", "passthrough", "-vf",
     "scale=in_color_matrix=bt709:in_range=tv:out_range=pc,format=bgr24", "-f", "rawvideo", "-"],
    stdout=subprocess.PIPE)
names = ["ref32", "real16", "reproj16", "real8", "reproj8", "real4", "reproj4"]
writers = {}
if not args.novideo:
    for n in names:
        writers[n] = subprocess.Popen(
            ["ffmpeg", "-v", "fatal", "-y", "-f", "rawvideo", "-pix_fmt", "bgr24", "-video_size", f"{W}x{H}",
             "-framerate", "60", "-i", "-", "-c:v", "libx264", "-preset", "fast", "-crf", "10",
             "-pix_fmt", "yuv420p", "-colorspace", "bt709", f"{args.out}_{n}.mkv"], stdin=subprocess.PIPE)

size = W * H * 3
scores = {n: [] for n in names[1:]}
v = 0
while True:
    sub = []
    for _ in range(PER):
        raw = reader.stdout.read(size)
        if len(raw) < size:
            break
        if len(sub) < OPEN:
            sub.append(np.frombuffer(raw, np.uint8).reshape(H, W, 3))
    if len(sub) < OPEN:
        break
    if v < args.first:
        v += 1
        continue
    base = v * PER
    lin = {}

    def get(j):
        if j not in lin:
            lin[j] = TO_LINEAR[sub[j]]
        return lin[j]

    out = {}
    acc = np.zeros((H, W, 3), np.float32)
    for j in range(OPEN):
        acc += TO_LINEAR[sub[j]]
    out["ref32"] = to_srgb(acc / OPEN)
    for r in (16, 8, 4):
        group = OPEN // r
        plain = np.zeros((H, W, 3), np.float32)
        filled = np.zeros((H, W, 3), np.float32)
        for k in range(r):
            real = k * group + group // 2
            src = get(real)
            plain += src
            for j in range(k * group, (k + 1) * group):
                filled += turned(src, base + real, base + j)
        out[f"real{r}"] = to_srgb(plain / r)
        out[f"reproj{r}"] = to_srgb(filled / OPEN)
    for n in names[1:]:
        scores[n].append(psnr(out[n], out["ref32"]))
    for n, w in writers.items():
        w.stdin.write(out[n].tobytes())
    print(f"frame {v}: " + "  ".join(f"{n} {scores[n][-1]:.1f}" for n in names[1:]), flush=True)
    v += 1
    if args.frames and v - args.first >= args.frames:
        break
reader.kill()
for w in writers.values():
    w.stdin.close()
    w.wait()
print("PSNR against ref32, dB (mean / lowest):")
for n in names[1:]:
    s = np.array(scores[n])
    print(f"  {n:9s} {s.mean():5.1f} / {s.min():5.1f}")

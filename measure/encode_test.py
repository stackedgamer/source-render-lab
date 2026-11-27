"""Compares encoder settings for the final video against a lossless render.

Usage: .venv/bin/python -I measure/encode_test.py <work dir> <ref.ll.mkv>... [--only NAME...]

Each reference (a lossless NV12 render, e.g. from SRL_RENDER_LOSSLESS=1
measure/hashrun.sh) is decoded once to raw NV12 in <work dir>, so the encoders get
the same input the capture layer pipes to ffmpeg. For every candidate below it
prints the bitrate, how fast the encoder ran (frames per second, encoding only)
and the quality against the reference: PSNR of luma (whole clip and worst frame) and of colour, and luma SSIM,
with frames paired by order (ffmpeg's psnr/ssim filters paired them wrongly here).
"""

import argparse
import os
import re
import subprocess
import time

import cv2
import numpy as np

CANDIDATES = {
    # No lookahead for H.264: with -rc-lookahead, h264_nvenc (ffmpeg 6.1) lost a
    # frame of 600 on a lego2 clip, which shifts everything after it.
    # NVENC's constant-quality mode needs -b:v 0 and an explicit -maxrate: without
    # one the encoder holds HEVC at about 17 Mbit/s whatever the CQ.
    # What the layer used until 2026-11-12.
    "h264 p4 cq19 (old)": ["-c:v", "h264_nvenc", "-preset", "p4", "-cq", "19"],
    "h264 p7 hq cq19 aq": ["-c:v", "h264_nvenc", "-preset", "p7", "-tune", "hq", "-rc", "vbr", "-cq", "19", "-b:v", "0", "-maxrate", "200M",
                           "-spatial-aq", "1", "-temporal-aq", "1", "-bf", "3", "-b_ref_mode", "middle"],
    "h264 p7 hq cq16 aq": ["-c:v", "h264_nvenc", "-preset", "p7", "-tune", "hq", "-rc", "vbr", "-cq", "16", "-b:v", "0", "-maxrate", "200M",
                           "-spatial-aq", "1", "-temporal-aq", "1", "-bf", "3", "-b_ref_mode", "middle"],
    "hevc p7 hq cq19 aq": ["-c:v", "hevc_nvenc", "-preset", "p7", "-tune", "hq", "-rc", "vbr", "-cq", "19", "-b:v", "0", "-maxrate", "200M",
                           "-spatial-aq", "1", "-temporal-aq", "1", "-rc-lookahead", "32", "-bf", "3", "-b_ref_mode", "middle"],
    "hevc10 p7 hq cq19 aq": ["-pix_fmt", "p010le", "-c:v", "hevc_nvenc", "-profile:v", "main10", "-preset", "p7", "-tune", "hq",
                             "-rc", "vbr", "-cq", "19", "-b:v", "0", "-maxrate", "200M", "-spatial-aq", "1", "-temporal-aq", "1",
                             "-rc-lookahead", "32", "-bf", "3", "-b_ref_mode", "middle"],
    "hevc10 p7 hq cq16 aq": ["-pix_fmt", "p010le", "-c:v", "hevc_nvenc", "-profile:v", "main10", "-preset", "p7", "-tune", "hq",
                             "-rc", "vbr", "-cq", "16", "-b:v", "0", "-maxrate", "200M", "-spatial-aq", "1", "-temporal-aq", "1",
                             "-rc-lookahead", "32", "-bf", "3", "-b_ref_mode", "middle"],
    "h264 p5 hq cq19 aq": ["-c:v", "h264_nvenc", "-preset", "p5", "-tune", "hq", "-rc", "vbr", "-cq", "19", "-b:v", "0", "-maxrate", "200M",
                           "-spatial-aq", "1", "-temporal-aq", "1", "-bf", "3", "-b_ref_mode", "middle"],
    "hevc p5 hq cq19 aq": ["-c:v", "hevc_nvenc", "-preset", "p5", "-tune", "hq", "-rc", "vbr", "-cq", "19", "-b:v", "0",
                           "-maxrate", "200M", "-spatial-aq", "1", "-temporal-aq", "1", "-rc-lookahead", "32", "-bf", "3",
                           "-b_ref_mode", "middle"],
    "hevc p5 hq cq16 aq": ["-c:v", "hevc_nvenc", "-preset", "p5", "-tune", "hq", "-rc", "vbr", "-cq", "16", "-b:v", "0",
                           "-maxrate", "200M", "-spatial-aq", "1", "-temporal-aq", "1", "-rc-lookahead", "32", "-bf", "3",
                           "-b_ref_mode", "middle"],
    "h264 p5 hq cq16 aq": ["-c:v", "h264_nvenc", "-preset", "p5", "-tune", "hq", "-rc", "vbr", "-cq", "16", "-b:v", "0",
                           "-maxrate", "200M", "-spatial-aq", "1", "-temporal-aq", "1", "-bf", "3",
                           "-b_ref_mode", "middle"],
    # SVR's default x264 setting, and a faster preset of it.
    "x264 slow crf15 (SVR)": ["-c:v", "libx264", "-preset", "slow", "-crf", "15"],
    "x264 veryfast crf15": ["-c:v", "libx264", "-preset", "veryfast", "-crf", "15"],
}

ap = argparse.ArgumentParser()
ap.add_argument("work")
ap.add_argument("refs", nargs="+")
ap.add_argument("--only", nargs="*")
args = ap.parse_args()
os.makedirs(args.work, exist_ok=True)
W, H = 1920, 1080
raw_in = ["-f", "rawvideo", "-pix_fmt", "nv12", "-video_size", f"{W}x{H}", "-framerate", "60"]


def ssim(a, b):
    """Mean SSIM of two 8-bit planes (Gaussian window, as in the SSIM paper)."""
    a, b = a.astype(np.float32), b.astype(np.float32)
    c1, c2 = (0.01 * 255) ** 2, (0.03 * 255) ** 2
    blur = lambda x: cv2.GaussianBlur(x, (11, 11), 1.5)
    ma, mb = blur(a), blur(b)
    va, vb, cov = blur(a * a) - ma * ma, blur(b * b) - mb * mb, blur(a * b) - ma * mb
    return float((((2 * ma * mb + c1) * (2 * cov + c2)) / ((ma * ma + mb * mb + c1) * (va + vb + c2))).mean())


def quality(enc, raw, frames):
    """Luma PSNR over the clip and of its worst frame, chroma PSNR, mean luma SSIM.
    Frames are paired by their order in the file, not by timestamp."""
    fs = W * H * 3 // 2
    ref = np.memmap(raw, np.uint8, "r").reshape(-1, fs)
    dec = subprocess.Popen(["ffmpeg", "-v", "error", "-i", enc, "-fps_mode", "passthrough", "-f", "rawvideo",
                            "-pix_fmt", "nv12", "-"], stdout=subprocess.PIPE)
    se_y = se_c = 0.0
    worst, ss = 99.0, []
    for i in range(frames):
        buf = dec.stdout.read(fs)
        if len(buf) < fs:
            print(f"    warning: {enc} has only {i} of {frames} frames")
            frames = i
            break
        e = np.frombuffer(buf, np.uint8)
        r = ref[i]
        dy = (e[:W * H].astype(np.float32) - r[:W * H]) ** 2
        dc = (e[W * H:].astype(np.float32) - r[W * H:]) ** 2
        se_y += dy.sum()
        se_c += dc.sum()
        worst = min(worst, 10 * np.log10(255 ** 2 / max(dy.mean(), 1e-9)))
        if i % 4 == 0:
            ss.append(ssim(e[:W * H].reshape(H, W), r[:W * H].reshape(H, W)))
    dec.wait()
    db = lambda se, n: 10 * np.log10(255 ** 2 / (se / n))
    return db(se_y, frames * W * H), worst, db(se_c, frames * W * H // 2), float(np.mean(ss))


def run(cmd):
    return subprocess.run(cmd, capture_output=True, text=True, check=True)


for ref in args.refs:
    name = os.path.basename(ref).split(".")[0]
    raw = os.path.join(args.work, name + ".nv12")
    if not os.path.exists(raw):
        run(["ffmpeg", "-v", "error", "-y", "-i", ref, "-fps_mode", "passthrough", "-f", "rawvideo", "-pix_fmt", "nv12", raw])
    frames = os.path.getsize(raw) // (W * H * 3 // 2)
    print(f"== {name}: {frames} frames")
    for label, enc in CANDIDATES.items():
        if args.only and not any(o in label for o in args.only):
            continue
        out = os.path.join(args.work, f"{name}.{re.sub(r'[^a-z0-9]+', '_', label.lower())}.mkv")
        t = time.time()
        run(["ffmpeg", "-v", "error", "-y", *raw_in, "-i", raw, *enc, "-colorspace", "bt709", "-color_primaries", "bt709",
             "-color_trc", "bt709", "-color_range", "tv", out])
        secs = time.time() - t
        mbit = os.path.getsize(out) * 8 / (frames / 60) / 1e6
        q = quality(out, raw, frames)
        print(f"  {label:24} {mbit:6.1f} Mbit/s  {frames / secs:6.1f} fps  "
              f"PSNR luma {q[0]:.2f} (worst frame {q[1]:.2f}), colour {q[2]:.2f} dB  SSIM luma {q[3]:.4f}")

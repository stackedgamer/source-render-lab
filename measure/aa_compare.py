"""Antialiasing checks on lossless renders (hash mode with lossless copies).

  match <a.ll.mkv> <b.ll.mkv>
      Whether two renders show the same camera, movement and world, with edge
      smoothing left out: per frame, the PSNR of the whole picture, the PSNR at
      1/8 size (8x8 blocks averaged, so smoothed edges barely count and a
      camera or object out of place still does), and the shift between the two
      pictures (phase correlation, in pixels). Judge against two renders with
      the same settings (the run-to-run noise).

  crops <out.png> <frame> <x> <y> <w> <h> <zoom> <a.ll.mkv> <b.ll.mkv> ...
      The same patch of one frame from each render, enlarged <zoom> times
      without smoothing (each pixel a square), side by side in the order given.

Usage: .venv/bin/python -I measure/aa_compare.py match|crops ...
"""

import subprocess
import sys

import numpy as np

W, H = 1920, 1080


def frames(path, fmt="gray", count=None):
    """Yields the video's frames as arrays (gray: H x W, rgb24: H x W x 3),
    all of them or the first `count`."""
    ch = 1 if fmt == "gray" else 3
    limit = ["-frames:v", str(count)] if count else []
    p = subprocess.Popen(["ffmpeg", "-v", "error", "-i", path, *limit, "-f", "rawvideo", "-pix_fmt", fmt, "-"],
                         stdout=subprocess.PIPE)
    size = W * H * ch
    while True:
        b = p.stdout.read(size)
        if len(b) < size:
            break
        a = np.frombuffer(b, np.uint8).reshape((H, W) if ch == 1 else (H, W, 3))
        yield a
    p.wait()


def psnr(a, b):
    mse = np.mean((a.astype(np.float64) - b.astype(np.float64)) ** 2)
    return float("inf") if mse == 0 else 10 * np.log10(255.0 ** 2 / mse)


def shift(a, b):
    """The shift of b against a, in pixels (phase correlation, parabola fit)."""
    a = a.astype(np.float64) - a.mean()
    b = b.astype(np.float64) - b.mean()
    win = np.outer(np.hanning(a.shape[0]), np.hanning(a.shape[1]))
    fa, fb = np.fft.fft2(a * win), np.fft.fft2(b * win)
    r = fa * np.conj(fb)
    r /= np.abs(r) + 1e-12
    c = np.fft.ifft2(r).real
    y, x = np.unravel_index(np.argmax(c), c.shape)

    def sub(cm, c0, cp):
        d = cm - 2 * c0 + cp
        return 0.0 if d == 0 else 0.5 * (cm - cp) / d

    h, w = c.shape
    dy = y + sub(c[(y - 1) % h, x], c[y, x], c[(y + 1) % h, x])
    dx = x + sub(c[y, (x - 1) % w], c[y, x], c[y, (x + 1) % w])
    if dy > h / 2:
        dy -= h
    if dx > w / 2:
        dx -= w
    return dx, dy


def small(a):
    return a.reshape(H // 8, 8, W // 8, 8).astype(np.float64).mean(axis=(1, 3))


def match(pa, pb):
    full, low, shifts = [], [], []
    for i, (a, b) in enumerate(zip(frames(pa), frames(pb))):
        full.append(psnr(a, b))
        low.append(psnr(small(a), small(b)))
        if i % 10 == 0:
            # The middle of the picture at full size, enough to find a shift.
            shifts.append(shift(a[284:796, 704:1216], b[284:796, 704:1216]))
    fin = [v for v in full if v != float("inf")]
    lin = [v for v in low if v != float("inf")]
    biggest = max(max(abs(dx), abs(dy)) for dx, dy in shifts)
    print(f"{len(full)} frames; whole picture: {len(full) - len(fin)} identical, "
          f"PSNR lowest {min(fin, default=float('inf')):.1f} dB, median {np.median(fin) if fin else float('inf'):.1f} dB; "
          f"at 1/8 size: lowest {min(lin, default=float('inf')):.1f} dB, median {np.median(lin) if lin else float('inf'):.1f} dB; "
          f"largest shift {biggest:.2f} px (every 10th frame)")


def crops(out, n, x, y, w, h, zoom, paths):
    tiles = []
    for p in paths:
        f = list(frames(p, "rgb24", n + 1))[n]
        t = f[y:y + h, x:x + w]
        tiles.append(np.repeat(np.repeat(t, zoom, axis=0), zoom, axis=1))
    gap = np.full((h * zoom, 6, 3), 255, np.uint8)
    row = [tiles[0]]
    for t in tiles[1:]:
        row += [gap, t]
    img = np.concatenate(row, axis=1)
    subprocess.run(["ffmpeg", "-v", "error", "-y", "-f", "rawvideo", "-pix_fmt", "rgb24",
                    "-video_size", f"{img.shape[1]}x{img.shape[0]}", "-i", "-", out],
                   input=img.tobytes(), check=True)
    print(f"wrote {out}")


if __name__ == "__main__":
    if len(sys.argv) >= 4 and sys.argv[1] == "match":
        match(sys.argv[2], sys.argv[3])
    elif len(sys.argv) >= 11 and sys.argv[1] == "crops":
        a = sys.argv
        crops(a[2], *map(int, a[3:9]), a[9:])
    else:
        sys.exit(__doc__)

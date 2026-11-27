"""Measures how far a rendered replay's picture and footsteps run behind the replay.

Usage: python3 -I measure/av_lag.py <replay> <video> <wav> [fps]

Recorded tick i belongs at i / tickrate seconds after the start of the video.

Picture: the change between consecutive video frames is compared with how far
the recorded view turned in the same interval, for every candidate lag; the lag
with the best correlation is where the picture really is.

Footsteps: srl_replay plays one when the recorded player leaves or touches the
ground. Each one's onset is found in the wav and compared with its tick.
"""

import math
import struct
import subprocess
import sys
import wave

replay_path, video_path, wav_path = sys.argv[1:4]
fps = float(sys.argv[4]) if len(sys.argv) > 4 else 60.0

b = open(replay_path, "rb").read()
first = b.index(b"\n") + 1
end = b.index(b"\0", first)
o = end + 3
pre, run = struct.unpack_from("<II", b, o)
post, tickrate = struct.unpack_from("<If", b, o + 16)
o += 36
total = pre + run + post
frames = [struct.unpack_from("<5f2i", b, o + i * 40) for i in range(total)]
FL_ONGROUND = 1


def view(t):
    """Recorded (pitch, yaw) at t seconds, between ticks."""
    x = min(max(t * tickrate, 0.0), total - 1.001)
    i = int(x)
    f = x - i
    a, c = frames[i], frames[i + 1]
    dyaw = (c[4] - a[4] + 180.0) % 360.0 - 180.0
    return a[3] + (c[3] - a[3]) * f, a[4] + dyaw * f


# --- picture
W, H = 96, 54
raw = subprocess.run(
    ["ffmpeg", "-v", "error", "-i", video_path, "-fps_mode", "passthrough", "-vf", f"scale={W}:{H},format=gray", "-f", "rawvideo", "-"],
    capture_output=True, check=True,
).stdout
n = len(raw) // (W * H)
change = [0.0]
for k in range(1, n):
    p, q = raw[(k - 1) * W * H:k * W * H], raw[k * W * H:(k + 1) * W * H]
    change.append(sum(abs(x - y) for x, y in zip(p, q)) / (W * H))


def correlation(lag, first=1, last=None):
    xs, ys = [], []
    for k in range(max(first, 1), last or n):
        t1, t0 = k / fps - lag, (k - 1) / fps - lag
        if t0 < 0 or t1 * tickrate > total - 2:
            continue
        (p1, y1), (p0, y0) = view(t1), view(t0)
        turn = math.hypot(p1 - p0, (y1 - y0 + 180.0) % 360.0 - 180.0)
        xs.append(math.log1p(turn))
        ys.append(math.log1p(change[k]))
    mx, my = sum(xs) / len(xs), sum(ys) / len(ys)
    cov = sum((x - mx) * (y - my) for x, y in zip(xs, ys))
    return cov / math.sqrt(sum((x - mx) ** 2 for x in xs) * sum((y - my) ** 2 for y in ys))


best = max((correlation(ms / 1000.0), ms) for ms in range(-60, 201, 2))
print(f"picture: {n} frames; best match {best[1]} ms behind the replay (correlation {best[0]:.3f}; "
      f"at 0 ms {correlation(0):.3f})")
# The same in 20 s windows, to see whether the picture drifts.
win = int(20 * fps)
if n >= 2 * win:
    parts = []
    for a in range(0, n - win + 1, win):
        c, ms = max((correlation(ms / 1000.0, a, a + win), ms) for ms in range(-60, 201, 2))
        parts.append(f"{a / fps:.0f}-{(a + win) / fps:.0f}s: {ms} ms")
    print("  picture by window:", ", ".join(parts))

# --- footsteps
w = wave.open(wav_path, "rb")
rate, channels, width = w.getframerate(), w.getnchannels(), w.getsampwidth()
pcm = w.readframes(w.getnframes())
samples = struct.unpack(f"<{len(pcm) // 2}h", pcm) if width == 2 else pcm
# Energy per millisecond. The bins follow the exact sample positions: at
# 44.1 kHz a millisecond is 44.1 samples, and bins of a whole 44 samples
# (as before 2026-11-12) ran 0.2% fast, which read as the footsteps drifting
# 2.3 ms later every second.
energy = []
nframes = len(samples) // channels
m = 0
while (m + 1) * rate // 1000 <= nframes:
    a0, a1 = m * rate // 1000, (m + 1) * rate // 1000
    chunk = samples[a0 * channels:a1 * channels]
    energy.append(sum(v * v for v in chunk) / len(chunk))
    m += 1

events = []
for i in range(1, total):
    if (frames[i][6] ^ frames[i - 1][6]) & FL_ONGROUND:
        if not events or i - events[-1] > 15:  # a bhop's landing and jump are one sound
            events.append(i)
lags = []
timed = []  # (seconds, lag) of each footstep found, to see drift
for i in events:
    t = int(i / tickrate * 1000)
    if t < 60 or t + 250 > len(energy):
        continue
    quiet = sorted(energy[t - 60:t - 10])[25]
    peak = max(energy[t - 10:t + 250])
    threshold = max(quiet * 8.0, peak * 0.05)
    onset = next((m for m in range(t - 10, t + 250) if energy[m] > threshold), None)
    if onset is not None and peak > quiet * 20:
        lags.append(onset - t)
        timed.append((t / 1000, onset - t))
lags.sort()
if lags:
    print(f"footsteps: {len(lags)} of {len(events)} found; onset behind the tick: "
          f"min {lags[0]} ms, median {lags[len(lags) // 2]} ms, max {lags[-1]} ms")
    print("  all:", " ".join(str(v) for v in lags))
    if len(timed) >= 4:
        # Drift: a straight line through lag against time.
        n = len(timed)
        mt = sum(t for t, _ in timed) / n
        ml = sum(v for _, v in timed) / n
        var = sum((t - mt) ** 2 for t, _ in timed)
        slope = sum((t - mt) * (v - ml) for t, v in timed) / var if var else 0.0
        print(f"  over time: {timed[0][0]:.1f}-{timed[-1][0]:.1f} s, trend {slope * 60:+.1f} ms per minute;",
              " ".join(f"{t:.0f}s:{v}" for t, v in timed))
else:
    print(f"footsteps: none of {len(events)} found")

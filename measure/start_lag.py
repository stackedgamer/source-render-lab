"""How late a replay render's picture is: the first frame where the bot moves out of its hold.

Usage: python3 -I measure/start_lag.py <video> <fps> [frames]

Render a replay from a moment the runner moves fast (e.g. "start": 20), with
"movie_delay_ticks": 0, "blur_samples": 1 and a high fps (240: 4 ms steps).
The bot is held on the start tick until playback starts with the movie, so the
first frame that differs from frame 0 says how far the picture trails the
server's clock (docs/replays.md, Sync).
"""

import subprocess
import sys

video, fps = sys.argv[1], float(sys.argv[2])
count = int(sys.argv[3]) if len(sys.argv) > 3 else 24
W, H = 320, 180
raw = subprocess.run(
    ["ffmpeg", "-v", "error", "-i", video, "-frames:v", str(count), "-vf", f"scale={W}:{H},format=gray", "-f", "rawvideo", "-"],
    capture_output=True, check=True,
).stdout
frames = [raw[i * W * H:(i + 1) * W * H] for i in range(len(raw) // (W * H))]


def change(a, b):
    return sum(abs(x - y) for x, y in zip(a, b)) / (W * H)


first = None
for k in range(1, len(frames)):
    d = change(frames[0], frames[k])
    print(f"frame {k:3d} at {1000 * k / fps:6.1f} ms: {d:6.2f} from frame 0, {change(frames[k - 1], frames[k]):6.2f} from the one before")
    if first is None and d > 0.5:
        first = k
if first is None:
    print("the bot never moves in these frames")
else:
    print(f"first moving frame {first}: the picture trails by {1000 * (first - 1) / fps:.1f}-{1000 * first / fps:.1f} ms")

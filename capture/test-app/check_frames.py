"""Checks a capture of test-app for dropped, repeated or out-of-order frames.

test-app writes each frame's number as 16 blocks along the top (white = bit set).
This decodes them from every video frame and checks they count 0, 1, 2, ...

Usage: python3 -I capture/test-app/check_frames.py out/test.mkv
"""

import json
import subprocess
import sys

path = sys.argv[1]
probe = json.loads(subprocess.run(
    ["ffprobe", "-v", "error", "-select_streams", "v:0", "-show_entries", "stream=width,height",
     "-of", "json", path], capture_output=True, check=True).stdout)
w, h = probe["streams"][0]["width"], probe["streams"][0]["height"]

proc = subprocess.Popen(["ffmpeg", "-v", "error", "-i", path, "-f", "rawvideo", "-pix_fmt", "gray", "-"],
                        stdout=subprocess.PIPE)
frame_size = w * h
numbers = []
while True:
    data = proc.stdout.read(frame_size)
    if len(data) < frame_size:
        break
    n = 0
    for bit in range(16):
        x, y = 16 + bit * 40 + 16, 32  # centre of block `bit`
        if data[y * w + x] > 180:
            n |= 1 << bit
    numbers.append(n)
proc.wait()

bad = [(i, n) for i, n in enumerate(numbers) if n != i]
print(f"{len(numbers)} frames, {w}x{h}")
if bad:
    print(f"{len(bad)} frames out of place, first few (video frame, decoded number): {bad[:10]}")
    sys.exit(1)
print("every frame present once, in order")

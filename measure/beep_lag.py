"""Measures how late a render's sound runs (Momentum, demos), from its test beeps.

Usage: .venv/bin/python -I measure/beep_lag.py <wav> <every> [fps]

Render with SRL_TEST_BEEPS=<every> (docs/testing.md): the game plays
buttons/blip1.wav (a 540 Hz tone) on the recording's first frame and on every
<every>th video frame after it (a demo: every <every>th tick, given the tick
rate as fps), so beep j belongs at j * every / fps seconds.
Each beep's start is where the 540 Hz level rose through half of its peak
near the expected time; the replay's own sounds carry little of that one tone.
"""

import sys
import wave

import numpy as np

TONE = 540.0
WIN = 0.004  # seconds per level step
# What this reads for blip1.wav itself placed at an exact time (the game's own
# file, 22.05 kHz, at 44.1 kHz): the time to rise through half its peak.
BIAS = 0.0077


def main():
    path, every = sys.argv[1], int(sys.argv[2])
    fps = float(sys.argv[3]) if len(sys.argv) > 3 else 60.0
    w = wave.open(path)
    rate, ch = w.getframerate(), w.getnchannels()
    a = np.frombuffer(w.readframes(w.getnframes()), dtype=np.int16).astype(float).reshape(-1, ch).mean(1)
    n = int(WIN * rate)
    t = np.arange(n) / rate
    probe = np.exp(-2j * np.pi * TONE * t) * np.hanning(n)
    hop = n // 4
    level = np.array([abs(np.dot(a[i : i + n], probe)) for i in range(0, len(a) - n, hop)])
    step = hop / rate
    lags = []
    j = 0
    while True:
        due = j * every / fps
        lo, hi = int((due - 0.05) / step), int((due + min(0.4, every / fps - 0.06)) / step)
        if hi >= len(level):
            break
        seg = level[max(lo, 0) : hi]
        top = int(np.argmax(seg))
        # back from the beep's peak to where it rose through half of it (the
        # beep before may still be fading at the window's start)
        start = top
        while start > 0 and seg[start - 1] >= seg[top] / 2:
            start -= 1
        start += max(lo, 0)
        lag = (start * step + WIN / 2 - BIAS - due) * 1000
        lags.append(lag)
        print(f"beep {j:3d} due {due:7.3f} s  late {lag:+7.1f} ms")
        j += 1
    if lags:
        lags = np.array(lags)
        print(f"{len(lags)} beeps: median {np.median(lags):+.1f} ms, {lags.min():+.1f} to {lags.max():+.1f}")


main()

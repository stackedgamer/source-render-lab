"""Checks an editor export with speed (docs/editor-media.md): every frame shows the file
frame the project's speed says (worked out again here, independently), flashes and beeps
land together, beeps keep their pitch. `make` writes the test clip to edit.

Usage: python3 -I measure/editor_speed.py make <clip.mkv>
       python3 -I measure/editor_speed.py check <project.json> <export.mp4>
"""
import json, math, struct, subprocess, sys

F = 705_600_000
FR = F // 60
W, H = 1280, 720


def make(path):
    """8 s at 60 fps: the frame number in 10 blocks along the top, a flash and a 1 kHz beep at 1, 3, 5, 7 s."""
    lum = (r"if(lt(Y\,90)\,if(mod(floor(N/pow(2\,floor(X/128)))\,2)\,235\,16)\,"
           r"if(eq(N\,60)+eq(N\,180)+eq(N\,300)+eq(N\,420)\,235\,90))")
    beep = "0.5*sin(2*PI*1000*t)*(between(t,1,1.1)+between(t,3,3.1)+between(t,5,5.1)+between(t,7,7.1))"
    subprocess.run(["ffmpeg", "-v", "error", "-y", "-f", "lavfi", "-i",
                    f"color=c=gray:s={W}x{H}:r=60:d=8,format=gray,geq=lum='{lum}'",
                    "-f", "lavfi", "-i", f"aevalsrc='{beep}':s=48000:d=8", "-c:v", "libx264", "-pix_fmt",
                    "yuv420p", "-crf", "12", "-g", "60", "-c:a", "aac", "-b:a", "320k", "-shortest", path], check=True)


def frames(path):
    """(index, coded frame number, flash) for every frame, the file's own frames."""
    data = subprocess.run(["ffmpeg", "-v", "error", "-i", path, "-an", "-fps_mode", "passthrough",
                           "-vf", f"scale={W}:{H},format=gray", "-f", "rawvideo", "-"], capture_output=True).stdout
    out = []
    for i in range(len(data) // (W * H)):
        f = data[i * W * H:(i + 1) * W * H]
        row = f[45 * W:46 * W]
        out.append((i, sum(1 << b for b in range(10) if row[64 + 128 * b] > 128), f[400 * W + 640] > 180))
    return out


def keyed_clock(keys, s):
    f = lambda k: keys[k][1] / 100
    s0 = keys[0][0]
    if s <= s0: return (s - s0) / f(0)
    tot = 0.0
    for k in range(len(keys) - 1):
        a, b = keys[k][0], keys[k + 1][0]
        sl = (f(k + 1) - f(k)) / (b - a)
        piece = lambda ds: ds / f(k) if sl == 0 else math.log1p(sl * ds / f(k)) / sl
        if s <= b: return tot + piece(s - a)
        tot += piece(b - a)
    return tot + (s - keys[-1][0]) / f(len(keys) - 1)


def source(c, t):
    sp = c.get('speed', 100.0)
    if not isinstance(sp, list):
        return c['from'] + ((t - c['at']) * round(sp * 100)) // 10000
    # Bisection on the clock (no closed form used here, unlike the editor).
    target = keyed_clock(sp, c['from']) + (t - c['at'])
    lo, hi = -10 * F, 100 * F
    for _ in range(200):
        mid = (lo + hi) / 2
        if keyed_clock(sp, mid) < target: lo = mid
        else: hi = mid
    return round(lo)

def check(proj, video):
    clips = [c for t in json.load(open(proj))['tracks'] if t['kind'] == 'video' for c in t['clips']]
    got = frames(video)
    bad, near = 0, 0
    for n, frame, flash in got:
        t = n * FR
        c = next(c for c in clips if c['at'] <= t < c['at'] + c['len'])
        s = source(c, t)
        want = s // FR
        if want != frame:
            edge = abs(s - round(s / FR) * FR) < 1000
            near += edge
            bad += not edge
            if bad <= 5 and not edge: print(f"frame {n}: shows {frame}, expected {want} (source {s / F:.6f} s)")
    print(f"{len(got)} frames; {len(got) - bad - near} as expected, {near} within 1000 flicks of a frame edge, {bad} wrong")

    # Flashes: the first output frame of each run of flash frames.
    flashes = [n for (n, _, f), prev in zip(got, [(0, 0, False)] + got) if f and not prev[2]]
    # Beeps: the 50 % rise of the 1 kHz bursts, on the file's own clock.
    a = subprocess.run(["ffmpeg", "-v", "error", "-copyts", "-i", video, "-vn", "-af", "aresample=first_pts=0",
                        "-ac", "1", "-ar", "48000", "-f", "f32le", "-"], capture_output=True).stdout
    x = struct.unpack(f"<{len(a)//4}f", a)
    win = 96  # 2 ms envelope
    env = [max(abs(v) for v in x[i:i + win]) for i in range(0, len(x) - win, win // 4)]
    beeps, on = [], False
    for k, e in enumerate(env):
        if not on and e > 0.5 * 0.5:
            # refine: the first sample over half the burst's amplitude
            i0 = k * win // 4
            i = next(i for i in range(max(0, i0 - win), i0 + win) if abs(x[i]) > 0.25)
            beeps.append(i)
            on = True
        elif on and e < 0.05:
            on = False
    print("flash (s) | beep onset (s) | beep - flash (ms) | beep pitch (Hz)")
    for f in flashes:
        b = min(beeps, key=lambda b: abs(b / 48000 - f / 60))
        seg = x[b + 480:b + 480 + 2400]
        ups = [i - 1 + seg[i - 1] / (seg[i - 1] - seg[i]) for i in range(1, len(seg)) if seg[i - 1] < 0 <= seg[i]]
        hz = (len(ups) - 1) * 48000 / (ups[-1] - ups[0])
        print(f"{f / 60:9.4f} | {b / 48000:9.4f} | {(b / 48000 - f / 60) * 1000:7.2f} | {hz:7.1f}")
    print(len(flashes), "flashes,", len(beeps), "rises over half the beep (the rest: echoes at beep ends)")


if __name__ == "__main__":
    if len(sys.argv) == 3 and sys.argv[1] == "make":
        make(sys.argv[2])
    elif len(sys.argv) == 4 and sys.argv[1] == "check":
        check(sys.argv[2], sys.argv[3])
    else:
        print(__doc__)

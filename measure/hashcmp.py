"""Compares two hash-mode renders (hash: true, or SRL_RENDER_HASH=1 with srl-render render): which
frames match, the PSNR of the rest (needs the .ll.mkv copies), the wavs and the
steps files. The Python twin of hashcmp.sh, for Windows; takes paths, not labels.

Usage: python -I measure/hashcmp.py <stem a> <stem b> [seconds of audio (6)]
       (a stem is the output path without extension, e.g. reference/windows/hash/edibles-6s-a)
"""

import os
import re
import shutil
import subprocess
import sys
import wave

HERE = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))


def ffmpeg():
    p = os.path.join(HERE, "win-tools", "ffmpeg", "bin", "ffmpeg.exe")
    return p if os.path.exists(p) else (shutil.which("ffmpeg") or "ffmpeg")


def hashes(stem):
    return [l.rsplit(",", 1)[1].strip() for l in open(stem + ".md5") if not l.startswith("#")]


def main():
    a, b = sys.argv[1], sys.argv[2]
    secs = float(sys.argv[3]) if len(sys.argv) > 3 else 6.0
    ha, hb = hashes(a), hashes(b)
    same = sum(x == y for x, y in zip(ha, hb))
    out = [f"{os.path.basename(a)} vs {os.path.basename(b)}: {same} of {min(len(ha), len(hb))} frames bit-identical"
           + (f" (frame counts {len(ha)} and {len(hb)})" if len(ha) != len(hb) else "")]
    if os.path.exists(a + ".ll.mkv") and os.path.exists(b + ".ll.mkv"):
        r = subprocess.run([ffmpeg(), "-v", "error", "-i", a + ".ll.mkv", "-i", b + ".ll.mkv", "-lavfi",
                            "psnr=stats_file=-", "-f", "null", "-"], capture_output=True, text=True)
        vals = [float(v) for v in re.findall(r"psnr_avg:(\S+)", r.stdout) if v != "inf"]
        if vals:
            out.append(f"PSNR of the other frames: lowest {min(vals):.1f} dB, median {sorted(vals)[len(vals) // 2]:.1f} dB")
    if os.path.exists(a + ".wav") and os.path.exists(b + ".wav"):
        wa, wb = wave.open(a + ".wav"), wave.open(b + ".wav")
        n = int(secs * wa.getframerate())
        da, db = wa.readframes(n), wb.readframes(n)
        if da == db:
            out.append("audio identical")
        else:
            w = wa.getsampwidth() * wa.getnchannels()
            i = next((i for i in range(0, min(len(da), len(db)), w) if da[i:i + w] != db[i:i + w]), min(len(da), len(db)))
            out.append(f"audio differs from {i / w / wa.getframerate():.3f} s")
    if os.path.exists(a + ".steps.txt") and os.path.exists(b + ".steps.txt"):
        sa, sb = open(a + ".steps.txt", "rb").read(), open(b + ".steps.txt", "rb").read()
        if sa == sb:
            out.append("steps identical")
        elif sa.replace(b"\r\n", b"\n") == sb.replace(b"\r\n", b"\n"):
            out.append("steps identical apart from line endings (SourceMod writes CRLF on Windows)")
        else:
            out.append("steps DIFFER")
    print("; ".join(out))


if __name__ == "__main__":
    main()

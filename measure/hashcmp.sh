#!/bin/bash
# Compares two hash-mode renders in out/hash (see measure/hashrun.sh): which frames
# match, the lowest PSNR of the rest (needs the .ll.mkv copies), and the wavs.
# Usage: measure/hashcmp.sh <label a> <label b> [seconds of audio (6)]
cd "$(dirname "$0")/../out/hash" || exit 1
a=$1 b=$2 secs=${3:-6}
paste <(grep -v '^#' "$a.md5" | awk -F, '{print $6}') <(grep -v '^#' "$b.md5" | awk -F, '{print $6}') \
    | awk '{n++; if ($1==$2) s++} END {printf "%s vs %s: %d of %d frames bit-identical", "'"$a"'", "'"$b"'", s, n}'
if [ -f "$a.ll.mkv" ] && [ -f "$b.ll.mkv" ]; then
    ffmpeg -v error -i "$a.ll.mkv" -i "$b.ll.mkv" -lavfi "psnr=stats_file=/dev/stdout" -f null - \
        | awk '{for(i=1;i<=NF;i++) if($i ~ /^psnr_avg:/){split($i,v,":"); if (v[2]!="inf" && (m=="" || v[2]+0<m)) m=v[2]+0}} END {if (m!="") printf "; lowest PSNR of the rest %.1f dB", m}'
fi
python3 -I - "$a.wav" "$b.wav" "$secs" <<'PY'
import sys, wave
a, b = wave.open(sys.argv[1]), wave.open(sys.argv[2])
n = int(float(sys.argv[3]) * 44100)
da, db = a.readframes(n), b.readframes(n)
if da == db:
    print("; audio identical")
else:
    i = next(i for i in range(0, min(len(da), len(db)), 4) if da[i:i+4] != db[i:i+4])
    print(f"; audio differs from {i / 4 / 44100:.3f} s")
PY

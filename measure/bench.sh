#!/bin/bash
# Measures how fast CS:S plays a replay, with or without the capture layer.
#
# Usage: measure/bench.sh <replay> <none|capture> [seconds of wall time (30)]
# Sets up like a replay render (runner/src/replay/render.rs), starts playback and the movie wav, waits,
# then reads the game time from srl_replay_status. With host_framerate F every
# frame is 1/F s of game time, so frames = game time x F.
# SRL_BENCH_CMDS: console commands to run before playback (e.g. "mat_queue_mode 2").
# SRL_CAPTURE_BLUR_MULT works as in a render. CSS_W/CSS_H as in srl-render run-css.
# Writes per-thread CPU and GPU load to out/bench-<label>.{threads,gpu}.
set -eu
here=$(cd "$(dirname "$0")/.." && pwd)
replay=$(realpath "$1")
mode=$2
wall=${3:-30}
fps=${SRL_CAPTURE_FPS:-60}
mult=${SRL_CAPTURE_BLUR_MULT:-1}
hf=$((fps * mult))
label=${SRL_BENCH_LABEL:-$mode}
srl="$here/target/release/srl-render"
rcon() { "$srl" rcon "$@"; }

read -r map tickrate < <(python3 -I - "$replay" <<'PY'
import struct, sys
b = open(sys.argv[1], "rb").read()
first = b.index(b"\n") + 1
end = b.index(b"\0", first)
o = end + 3
tick = struct.unpack_from("<f", b, o + 20)[0]
print(b[first:end].decode(), int(tick))
PY
)
# A previous game may still be closing.
for _ in $(seq 1 15); do pgrep -x cstrike_linux64 > /dev/null || break; sleep 1; done
mkdir -p "$here/css/cstrike/data" "$here/out"
cp "$replay" "$here/css/cstrike/data/render.replay"
find "$here/css/cstrike" -maxdepth 1 -iname 'srlmovie.wav' -delete
log="$here/out/bench-$label.log"

env=()
if [ "$mode" = capture ]; then
    env=(SRL_CAPTURE_OUT="${SRL_BENCH_OUT:-$here/out/bench.mkv}" SRL_CAPTURE_FPS="$fps" SRL_CAPTURE_BLUR_MULT="$mult")
fi
env "${env[@]}" ${SRL_SKIP_READBACK:+SRL_SKIP_READBACK=1} setsid "$srl" run-css -condebug -tickrate "$tickrate" +map "$map" > "$log" 2>&1 &
game=$!
cleanup() {
    pgrep -x cstrike_linux64 > /dev/null || return 0
    timeout 5 "$srl" rcon quit > /dev/null 2>&1 || true
    for _ in $(seq 1 10); do pgrep -x cstrike_linux64 > /dev/null || return 0; sleep 1; done
    pkill -9 -x cstrike_linux64 || true
}
trap cleanup EXIT

rcon "status" > /dev/null
rcon "exec srl_render" "host_framerate $hf" "mp_restartgame 1" > /dev/null
for _ in $(seq 1 30); do
    sleep 1
    rcon "status" | grep -q ' BOT ' && break
done
sleep 2
[ -z "${SRL_BENCH_CMDS:-}" ] || rcon "$SRL_BENCH_CMDS" > /dev/null
rcon "srl_replay_load data/render.replay" "srl_replay_prepare 0" > /dev/null
rcon "mat_queue_mode" "host_framerate" | grep -aE '^"' | sed 's/^/bench: /'
sleep 3
pid=$(pgrep -n -x cstrike_linux64 || true)

# SRL_BENCH_NOMOVIE=1: play without startmovie (no audio recording).
movie="; startmovie srlmovie wav"
[ -z "${SRL_BENCH_NOMOVIE:-}" ] || movie=""
rcon "srl_replay_start$movie" > /dev/null
t0=$(date +%s.%N)
# Load samples over the middle of the run.
( sleep 5; top -H -b -d 5 -n 3 -p "$pid" > "$here/out/bench-$label.threads" ) &
sampler=$!
nvidia-smi dmon -s u -c "$((wall - 2))" > "$here/out/bench-$label.gpu" 2>/dev/null &
gpumon=$!
sleep "$wall"
status=$(rcon "srl_replay_status" | grep -a srl_replay)
t1=$(date +%s.%N)
wait $sampler $gpumon 2>/dev/null || true
python3 -I - "$status" "$t0" "$t1" "$hf" "$fps" "$label" <<'PY'
import re, sys
status, t0, t1, hf, fps, label = sys.argv[1], float(sys.argv[2]), float(sys.argv[3]), int(sys.argv[4]), int(sys.argv[5]), sys.argv[6]
game = float(re.search(r"([\d.]+) s of game time", status).group(1))
wall = t1 - t0
frames = game * hf
print(f"bench {label}: {game:.2f} s of game time in {wall:.2f} s: {frames / wall:.1f} game fps, {game * fps / wall:.1f} video fps")
PY
grep -a '\[srl-capture\]' "$log" | tail -3 | sed 's/^/bench: /' || true
rcon "endmovie" "quit" > /dev/null 2>&1 || true
sleep 3
trap - EXIT
cleanup
# The layer's own figures, printed when the game closes its device.
grep -a '\[srl-capture\] \(done\|layer work\|window presents\)' "$log" | sed 's/^/bench: /' || true

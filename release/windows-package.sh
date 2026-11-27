#!/bin/bash
# Puts together a Windows folder that runs as it is (docs/release.md): the
# programs from windows-build.sh in the places the runner looks for them, the
# CS:S game folder (our config, Metamod, SourceMod, srl_tickrate, srl_replay),
# ffmpeg, the readme, guide and licences. Zips it.
# --test adds what a test round on a Windows PC needs: the private test steps
# and brief, the source as committed (the PC has no git), the test's replay,
# demo and map, and anything named after --with.
# Usage: SRL_WIN_BUILD=<folder> release/windows-package.sh <out.zip> [--test [--with <path in the project>...]]
set -eu
here=$(cd "$(dirname "$0")/.." && pwd)
w=${SRL_WIN_BUILD:?set SRL_WIN_BUILD as for windows-build.sh}
zip_out=$(realpath -m "${1:?usage: $0 <out.zip> [--test [--with path...]]}")
shift
test_round=false
[ "${1:-}" = --test ] && { test_round=true; shift; }
bin="$w/target/x86_64-pc-windows-msvc/release"
ffmpeg=$(ls -d "$w"/dl/ffmpeg/*/bin | head -1)
stage="$w/package/source-render-lab"
rm -rf "$w/package"
mkdir -p "$stage/target/release" "$stage/clock" "$stage/capture/manifest" "$stage/win-tools/ffmpeg/bin" "$stage/out"
cd "$here"

cp "$bin"/srl-render-app.exe "$bin"/srl-render.exe "$bin"/srl-edit.exe "$bin"/srl_capture_layer.dll "$stage/target/release/"
cp "$bin/srl_clock.dll" "$stage/clock/"
cp -r capture/manifest/windows "$stage/capture/manifest/"
cp "$ffmpeg"/ffmpeg.exe "$ffmpeg"/ffprobe.exe "$stage/win-tools/ffmpeg/bin/"
cp "$ffmpeg"/../LICENSE.txt "$stage/win-tools/ffmpeg/"

# The game folder: what git tracks, then the add-ons' Windows files (Linux's
# .so and SourceMod's compiler and logs left out).
git ls-files css/cstrike | while read -r f; do mkdir -p "$stage/$(dirname "$f")"; cp "$f" "$stage/$f"; done
g=css/cstrike/addons
mkdir -p "$stage/$g/srl_tickrate"
cp "$bin/srl_tickrate.dll" "$stage/$g/srl_tickrate/"
rsync -a --exclude='*.so' --exclude=linux64 "$g/metamod/" "$stage/$g/metamod/"
rsync -a --exclude='*.so' --exclude=scripting --exclude=logs "$g/sourcemod/" "$stage/$g/sourcemod/"
mkdir -p "$stage/css/cstrike/maps"

# What a user reads: the readme, the guide, the licences of this project and of what's bundled.
cp README.md LICENSE THIRD-PARTY.md "$stage/"
mkdir -p "$stage/docs"
cp docs/guide.md "$stage/docs/"

if $test_round; then
    cp release/windows-test.md "$stage/WINDOWS-TEST.md"
    cp release/windows-handover.md "$stage/HANDOVER.md"
    mkdir -p "$stage/source"
    git archive main | tar -x -C "$stage/source"
    for f in jobs/windows-check.json jobs/windows-camera.json data/run3075.replay data/demos/hyperion.dem css/cstrike/maps/bhop_edibles_v1.bsp; do
        mkdir -p "$stage/$(dirname "$f")"
        cp "$f" "$stage/$f"
    done
    while [ $# -gt 0 ]; do
        [ "$1" = --with ] && shift
        mkdir -p "$stage/$(dirname "$1")"
        cp -r "$1" "$stage/$1"
        shift
    done
fi

rm -f "$zip_out"
(cd "$w/package" && zip -qr "$zip_out" source-render-lab)
echo "wrote $zip_out ($(du -h "$zip_out" | cut -f1))"

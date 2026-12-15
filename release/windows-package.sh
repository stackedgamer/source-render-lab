#!/bin/bash
# Puts together a Windows folder that runs as it is (docs/release.md): the
# programs from windows-build.sh, the app at its top where people look, the
# CS:S game folder (our config, Metamod, SourceMod, srl_tickrate, srl_replay),
# TF2's, DoD:S's and HL2DM's (config, Metamod, srl_tickrate), ffmpeg, DXVK for
# Momentum, the readme, guide and licences. Zips it.
# --test adds what a test round on a Windows PC needs: the private test steps
# and brief, the source as committed here (the PC has no git), the test's replay,
# demo and map, and anything named after --with.
# Usage: SRL_WIN_BUILD=<folder> release/windows-package.sh <out.zip> [--test [--with <path in the project>...]]
set -eu
here=$(cd "$(dirname "$0")/.." && pwd)
w=${SRL_WIN_BUILD:?set SRL_WIN_BUILD as for windows-build.sh}
zip_out=$(realpath -m "${1:?usage: $0 <out.zip> [--test [--with path...]]}")
shift
test_round=false
[ "${1:-}" = --test ] && { test_round=true; shift; }
bin="$w/target/x86_64-pc-windows-msvc/dist"
# Our own ffmpeg build (ffmpeg-build.sh): ffmpeg and ffprobe share one copy of the libraries.
ffmpeg="$w/dl/ffmpeg/srl-ffmpeg/bin"
[ -f "$ffmpeg/ffmpeg.exe" ] || { echo "windows-package: no ffmpeg in $ffmpeg (release/ffmpeg-build.sh windows)"; exit 1; }
# DXVK's Windows release, for Momentum (it draws with D3D11; docs/release.md): the version Momentum ships on Linux.
dxvk_dir=downloads/dxvk-2.6.2
[ -f "$here/$dxvk_dir/dxvk-2.6.2/x64/d3d11.dll" ] || { echo "windows-package: no DXVK in $dxvk_dir (docs/release.md)"; exit 1; }
stage="$w/package/source-render-lab"
rm -rf "$w/package"
mkdir -p "$stage/clock" "$stage/capture/manifest/windows" "$stage/ffmpeg/bin" "$stage/out" "$stage/dxvk"
cd "$here"

# The runner finds the folder from beside the programs (capture/manifest); the layer's manifest points at the top.
cp "$bin"/srl-render-app.exe "$bin"/srl-render.exe "$bin"/srl-edit.exe "$bin"/srl_capture_layer.dll "$stage/"
cp "$bin/srl_clock.dll" "$stage/clock/"
sed 's#"library_path": *"[^"]*"#"library_path": "..\\\\..\\\\..\\\\srl_capture_layer.dll"#' \
    capture/manifest/windows/VkLayer_SRL_capture.json > "$stage/capture/manifest/windows/VkLayer_SRL_capture.json"
# The libraries beside them, where Windows looks first.
cp "$ffmpeg"/ffmpeg.exe "$ffmpeg"/ffprobe.exe "$ffmpeg"/*.dll "$stage/ffmpeg/bin/"
cp "$ffmpeg"/../LICENSE.txt "$stage/ffmpeg/"
cp "$dxvk_dir"/dxvk-2.6.2/x64/dxgi.dll "$dxvk_dir"/dxvk-2.6.2/x64/d3d11.dll "$dxvk_dir"/LICENSE "$stage/dxvk/"

# The game folders (CS:S, Momentum): what git tracks, then the CS:S add-ons' Windows files (Linux's
# .so, Metamod's own win64/ that bin/x64 copies, SourceMod's compiler and logs left out).
git ls-files css/cstrike momentum | while read -r f; do mkdir -p "$stage/$(dirname "$f")"; cp "$f" "$stage/$f"; done
g=css/cstrike/addons
mkdir -p "$stage/$g/srl_tickrate"
cp "$bin/srl_tickrate.dll" "$stage/$g/srl_tickrate/"
rsync -a --exclude='*.so' --exclude=linux64 --exclude=win64 "$g/metamod/" "$stage/$g/metamod/"
# GeoIP (a 50 MB city database) loads only when a plugin asks for it; none of ours does. data/: what SourceMod
# writes while running (its preferences database, the admin cache), made again when missing.
rsync -a --exclude='*.so' --exclude=scripting --exclude=logs --exclude=geoip --exclude='geoip.ext.*' \
    --exclude='/data/sqlite/*' --exclude=/data/admin_cache_dump.txt "$g/sourcemod/" "$stage/$g/sourcemod/"
release/trim-addons.sh "$stage/$g"
mkdir -p "$stage/css/cstrike/maps"
release/other-games.sh "$stage" x64 dll

# What a user reads: the readme, the guide, the licences of this project and of what's bundled.
cp README.md LICENSE THIRD-PARTY.md "$stage/"
mkdir -p "$stage/docs"
cp docs/guide.md "$stage/docs/"

if $test_round; then
    cp release/windows-test.md "$stage/WINDOWS-TEST.md"
    cp release/windows-handover.md "$stage/HANDOVER.md"
    mkdir -p "$stage/source"
    git archive HEAD | tar -x -C "$stage/source"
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
# -X: no owner ids or other extra attributes in the zip. -9: zip is what Windows opens without help, so the most of it.
(cd "$w/package" && zip -9qrX "$zip_out" source-render-lab)
echo "wrote $zip_out ($(du -h "$zip_out" | cut -f1))"
# Nothing that identifies who or what built it (docs/release.md); a test round's zip holds private files on purpose.
$test_round || release/check-download.sh "$zip_out" "$w"

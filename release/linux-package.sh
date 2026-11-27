#!/bin/bash
# Puts together the Linux download (docs/release.md): a folder that runs as it is, the app at its top, with the
# programs and libraries from linux-build.sh, the CS:S game folder (our config, Metamod, SourceMod, srl_tickrate,
# srl_replay), ffmpeg, the readme, guide and licences. Packs it as a .tar.gz.
# Usage: SRL_LINUX_BUILD=<folder> release/linux-package.sh <out.tar.gz>
set -eu
here=$(cd "$(dirname "$0")/.." && pwd)
l=${SRL_LINUX_BUILD:?set SRL_LINUX_BUILD as for linux-build.sh}
out=$(realpath -m "${1:?usage: $0 <out.tar.gz>}")
bin="$l/target/x86_64-unknown-linux-gnu/release"
ffmpeg=$(ls -d "$l"/dl/ffmpeg/*/bin | head -1)
stage="$l/package/source-render-lab"
rm -rf "$l/package"
mkdir -p "$stage/clock" "$stage/fastfiles" "$stage/capture/manifest/linux" "$stage/ffmpeg/bin" "$stage/out"
cd "$here"

# The programs at the top, where people look; the runner finds the folder from beside them (capture/manifest).
cp "$bin"/srl-render-app "$bin"/srl-render "$bin"/srl-edit "$bin"/libsrl_capture_layer.so "$stage/"
# Without debug info (the app: 250 MB down to 60; Zig's own libc pieces carry the build folder's paths in theirs);
# function names stay for backtraces.
strip --strip-debug "$stage"/srl-render-app "$stage"/srl-render "$stage"/srl-edit "$stage"/libsrl_capture_layer.so
cp "$l/game/srl_clock.so" "$stage/clock/"
cp "$l/game/srl_fastfiles.so" "$stage/fastfiles/"
strip --strip-debug "$stage"/clock/srl_clock.so "$stage"/fastfiles/srl_fastfiles.so
sed 's#"library_path": *"[^"]*"#"library_path": "../../../libsrl_capture_layer.so"#' \
    capture/manifest/linux/VkLayer_SRL_capture.json > "$stage/capture/manifest/linux/VkLayer_SRL_capture.json"
cp "$ffmpeg"/ffmpeg "$ffmpeg"/ffprobe "$stage/ffmpeg/bin/"
cp "$ffmpeg"/../LICENSE.txt "$stage/ffmpeg/"

# The game folder: what git tracks, then the add-ons' Linux files (Windows' .dll and SourceMod's compiler and logs
# left out), and srl_tickrate built for older systems.
git ls-files css/cstrike | while read -r f; do mkdir -p "$stage/$(dirname "$f")"; cp "$f" "$stage/$f"; done
g=css/cstrike/addons
mkdir -p "$stage/$g/srl_tickrate" "$stage/css/cstrike/maps"
cp "$l/game/srl_tickrate.so" "$stage/$g/srl_tickrate/"
strip --strip-debug "$stage/$g/srl_tickrate/srl_tickrate.so"
rsync -a --exclude='*.dll' --exclude=win64 "$g/metamod/" "$stage/$g/metamod/"
# GeoIP (a 50 MB city database) loads only when a plugin asks for it; none of ours does. data/: what SourceMod
# writes while running (its preferences database, the admin cache), made again when missing.
rsync -a --exclude='*.dll' --exclude=win64 --exclude=scripting --exclude=logs --exclude=geoip --exclude='geoip.ext.*' \
    --exclude='/data/sqlite/*' --exclude=/data/admin_cache_dump.txt "$g/sourcemod/" "$stage/$g/sourcemod/"
[ -f "$stage/$g/sourcemod/plugins/srl_replay.smx" ] || { echo "linux-package: srl_replay.smx missing (replay-plugin/build.sh)"; exit 1; }

# What a user reads: the readme, the guide, the licences of this project and of what's bundled.
cp README.md LICENSE THIRD-PARTY.md "$stage/"
mkdir -p "$stage/docs"
cp docs/guide.md "$stage/docs/"

rm -f "$out"
# No owner names in the archive (tar records them for every file).
tar -C "$l/package" --owner=0 --group=0 --numeric-owner -czf "$out" source-render-lab
echo "wrote $out ($(du -h "$out" | cut -f1))"
# Nothing that identifies who or what built it (docs/release.md).
release/check-download.sh "$out" "$l"

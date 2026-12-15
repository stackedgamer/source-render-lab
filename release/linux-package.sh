#!/bin/bash
# Puts together the Linux download (docs/release.md): a folder that runs as it is, the app at its top, with the
# programs and libraries from linux-build.sh, the CS:S game folder (our config, Metamod, SourceMod, srl_tickrate,
# srl_replay), TF2's, DoD:S's and HL2DM's (config, Metamod, srl_tickrate), ffmpeg, the readme, guide and licences.
# Packs it as a .tar.xz.
# Usage: SRL_LINUX_BUILD=<folder> release/linux-package.sh <out.tar.xz>
set -eu
here=$(cd "$(dirname "$0")/.." && pwd)
l=${SRL_LINUX_BUILD:?set SRL_LINUX_BUILD as for linux-build.sh}
out=$(realpath -m "${1:?usage: $0 <out.tar.xz>}")
bin="$l/target/x86_64-unknown-linux-gnu/dist"
# Our own ffmpeg build (ffmpeg-build.sh): ffmpeg and ffprobe share one copy of the libraries.
ffmpeg="$l/dl/ffmpeg/srl-ffmpeg/bin"
[ -x "$ffmpeg/ffmpeg" ] || { echo "linux-package: no ffmpeg in $ffmpeg (release/ffmpeg-build.sh linux)"; exit 1; }
stage="$l/package/source-render-lab"
rm -rf "$l/package"
mkdir -p "$stage/clock" "$stage/fastfiles" "$stage/capture/manifest/linux" "$stage/ffmpeg/bin" "$stage/ffmpeg/lib" "$stage/out"
cd "$here"

# The programs at the top, where people look; the runner finds the folder from beside them (capture/manifest).
cp "$bin"/srl-render-app "$bin"/srl-render "$bin"/srl-edit "$bin"/libsrl_capture_layer.so "$stage/"
# Without debug info or symbol tables (Zig's own libc pieces carry the build folder's paths in theirs), as the
# Windows programs are; what other programs call stays (the dynamic symbols).
strip "$stage"/srl-render-app "$stage"/srl-render "$stage"/srl-edit "$stage"/libsrl_capture_layer.so
cp "$l/game/srl_clock.so" "$stage/clock/"
cp "$l/game/srl_fastfiles.so" "$stage/fastfiles/"
strip "$stage"/clock/srl_clock.so "$stage"/fastfiles/srl_fastfiles.so
sed 's#"library_path": *"[^"]*"#"library_path": "../../../libsrl_capture_layer.so"#' \
    capture/manifest/linux/VkLayer_SRL_capture.json > "$stage/capture/manifest/linux/VkLayer_SRL_capture.json"
cp "$ffmpeg"/ffmpeg "$ffmpeg"/ffprobe "$stage/ffmpeg/bin/"
# The libraries, by the names the programs ask for; they look in ../lib (RPATH $ORIGIN/../lib).
cp "$ffmpeg"/../lib/lib*.so.* "$stage/ffmpeg/lib/"
cp "$ffmpeg"/../LICENSE.txt "$stage/ffmpeg/"

# The game folders (CS:S, Momentum): what git tracks, then the CS:S add-ons' Linux files (Windows' .dll and SourceMod's compiler and logs
# left out), and srl_tickrate built for older systems.
git ls-files css/cstrike momentum | while read -r f; do mkdir -p "$stage/$(dirname "$f")"; cp "$f" "$stage/$f"; done
g=css/cstrike/addons
mkdir -p "$stage/$g/srl_tickrate" "$stage/css/cstrike/maps"
cp "$l/game/srl_tickrate.so" "$stage/$g/srl_tickrate/"
strip "$stage/$g/srl_tickrate/srl_tickrate.so"
rsync -a --exclude='*.dll' --exclude=win64 "$g/metamod/" "$stage/$g/metamod/"
# GeoIP (a 50 MB city database) loads only when a plugin asks for it; none of ours does. data/: what SourceMod
# writes while running (its preferences database, the admin cache), made again when missing.
rsync -a --exclude='*.dll' --exclude=win64 --exclude=scripting --exclude=logs --exclude=geoip --exclude='geoip.ext.*' \
    --exclude='/data/sqlite/*' --exclude=/data/admin_cache_dump.txt "$g/sourcemod/" "$stage/$g/sourcemod/"
release/trim-addons.sh "$stage/$g"
[ -f "$stage/$g/sourcemod/plugins/srl_replay.smx" ] || { echo "linux-package: srl_replay.smx missing (replay-plugin/build.sh)"; exit 1; }
release/other-games.sh "$stage" linux64 so

# What a user reads: the readme, the guide, the licences of this project and of what's bundled.
cp README.md LICENSE THIRD-PARTY.md "$stage/"
mkdir -p "$stage/docs"
cp docs/guide.md "$stage/docs/"

rm -f "$out"
# No owner names in the archive (tar records them for every file). xz: about 30 % smaller than gzip on ffmpeg.
tar -C "$l/package" --owner=0 --group=0 --numeric-owner -cf - source-render-lab | xz -9 -T2 > "$out"
echo "wrote $out ($(du -h "$out" | cut -f1))"
# Nothing that identifies who or what built it (docs/release.md).
release/check-download.sh "$out" "$l"

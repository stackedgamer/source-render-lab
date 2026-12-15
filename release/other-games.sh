#!/bin/bash
# Puts the other games' folders (TF2, DoD:S, HL2DM) in a staged download: what git tracks (our config) and what a
# render loads (Profile::plugin_files): Metamod's loader and hl2dm build, and srl_tickrate, taken from the staged
# CS:S folder, the same files for every game (docs/game-hooks.md). Run after the CS:S add-ons are staged and trimmed.
# Usage: release/other-games.sh <stage> <linux64|x64> <so|dll>
set -eu
stage=${1:?usage: $0 <stage> <bin> <ext>}
bin=${2:?}
ext=${3:?}
from="$stage/css/cstrike/addons"
for d in tf2/tf dods/dod hl2dm/hl2mp; do
    git ls-files "$d" | while read -r f; do mkdir -p "$stage/$(dirname "$f")"; cp "$f" "$stage/$f"; done
    a="$stage/$d/addons"
    mkdir -p "$a/metamod/bin/$bin" "$a/srl_tickrate" "$stage/$d/maps"
    cp "$from/metamod/bin/$bin/server.$ext" "$from/metamod/bin/$bin/metamod.2.hl2dm.$ext" "$a/metamod/bin/$bin/"
    cp "$from/srl_tickrate/srl_tickrate.$ext" "$a/srl_tickrate/"
done

#!/bin/bash
# Builds srl_tickrate.so (64-bit Metamod:Source plugin) for CS:S (default), TF2,
# DoD:S or HL2DM and installs it into that game's folder (css/cstrike, tf2/tf,
# dods/dod, hl2dm/hl2mp) addons/srl_tickrate; DoD:S and HL2DM get the TF2 build
# (same engine branch) and, if their folder has none, TF2's Metamod files.
# Usage: tickrate/build.sh [css|tf2|dods|hl2dm]. Needs the Metamod:Source
# 1.12 source and the game's SDK headers in downloads/sdk (shallow clones of
# alliedmodders/metamod-source 1.12-dev and alliedmodders/hl2sdk css / tf2).
set -eu
here=$(cd "$(dirname "$0")" && pwd)
sdk="$here/../downloads/sdk"
mms="$sdk/metamod-source"
case "${1:-css}" in
    css) hl2="$sdk/hl2sdk-css"; out="$here/../css/cstrike/addons/srl_tickrate"; engine="-DSOURCE_ENGINE=6 -DSE_CSS=6" ;;
    tf2) hl2="$sdk/hl2sdk-tf2"; out="$here/../tf2/tf/addons/srl_tickrate"; engine="-DSOURCE_ENGINE=12 -DSE_TF2=12" ;;
    dods|hl2dm)
        game=$([ "$1" = dods ] && echo dods/dod || echo hl2dm/hl2mp)
        hl2="$sdk/hl2sdk-tf2"; out="$here/../$game/addons/srl_tickrate"; engine="-DSOURCE_ENGINE=12 -DSE_TF2=12"
        mm="$here/../$game/addons/metamod/bin/linux64"
        if [ ! -e "$mm/server.so" ]; then
            mkdir -p "$mm" && cp "$here/../tf2/tf/addons/metamod/bin/linux64/"{server.so,metamod.2.hl2dm.so} "$mm/"
            echo "copied TF2's Metamod into $mm"
        fi ;;
    *) echo "usage: $0 [css|tf2|dods|hl2dm]" >&2; exit 1 ;;
esac
out=${SRL_BUILD_OUT:-$out}
mkdir -p "$out"
"${CXX:-g++}" -shared -fPIC -O2 -m64 -std=c++14 -fno-strict-aliasing -fvisibility=hidden -fvisibility-inlines-hidden \
    -fno-exceptions -fno-rtti -w \
    $engine -DSE_DOTA=99 \
    -DLINUX -D_LINUX -DPOSIX -DGNUC -DCOMPILER_GCC -DPLATFORM_64BITS -DX64BITS -DNDEBUG \
    -Dstricmp=strcasecmp -D_stricmp=strcasecmp -D_snprintf=snprintf -D_vsnprintf=vsnprintf -DHAVE_STDINT_H \
    -I"$mms/core" -I"$mms/core/sourcehook" \
    -I"$hl2/public" -I"$hl2/public/engine" -I"$hl2/public/game/server" -I"$hl2/public/tier0" -I"$hl2/public/tier1" \
    "$here/srl_tickrate.cpp" \
    -static-libgcc -static-libstdc++ -Wl,--no-undefined \
    -o "$out/srl_tickrate.so"
echo "built $out/srl_tickrate.so"

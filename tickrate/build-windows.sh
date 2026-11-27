#!/bin/bash
# Windows twin of build.sh: builds srl_tickrate.dll (64-bit Metamod:Source plugin)
# for CS:S (default), TF2, DoD:S or HL2DM with MSVC and installs it into that
# game's folder addons/srl_tickrate (the last two get the TF2 build).
# Usage: tickrate/build-windows.sh [css|tf2|dods|hl2dm].
# Run from Git Bash after `source win-tools/env.sh` (MSVC in PATH, INCLUDE, LIB).
# Needs the same sources as build.sh, here in win-tools/src: metamod-source
# (1.12-dev, commit 4e031eb571f5978eea8207b5d915c9cd0e8d6c58) and hl2sdk-css /
# hl2sdk-tf2 (alliedmodders/hl2sdk branches css, tf2).
# SRL_WIN_READPIXELS_SLOT / SRL_WIN_GETRENDERCONTEXT_SLOT: the readback skip's
# vtable slots in the Windows engine: 98 and 101, read from engine.dll's
# CVideoMode_Common::ReadScreenPixels (offsets 0x310, 0x328; 2025 x64 build),
# the same as Linux (TF2's Linux engine uses the same slots). -1 leaves the readback on.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
src="$here/../win-tools/src"
mms=$(cygpath -w "$src/metamod-source")
case "${1:-css}" in
    css) hl2=$(cygpath -w "$src/hl2sdk-css"); out="$here/../css/cstrike/addons/srl_tickrate"; engine="-DSOURCE_ENGINE=6 -DSE_CSS=6" ;;
    tf2) hl2=$(cygpath -w "$src/hl2sdk-tf2"); out="$here/../tf2/tf/addons/srl_tickrate"; engine="-DSOURCE_ENGINE=12 -DSE_TF2=12" ;;
    dods) hl2=$(cygpath -w "$src/hl2sdk-tf2"); out="$here/../dods/dod/addons/srl_tickrate"; engine="-DSOURCE_ENGINE=12 -DSE_TF2=12" ;;
    hl2dm) hl2=$(cygpath -w "$src/hl2sdk-tf2"); out="$here/../hl2dm/hl2mp/addons/srl_tickrate"; engine="-DSOURCE_ENGINE=12 -DSE_TF2=12" ;;
    *) echo "usage: $0 [css|tf2|dods|hl2dm]" >&2; exit 1 ;;
esac
mkdir -p "$out" "$here/../target/tickrate"
cd "$here/../target/tickrate"
cl -nologo -LD -O2 -MT -EHs-c- -GR- -W0 -std:c++14 -Zc:threadSafeInit- \
    $engine -DSE_DOTA=99 \
    -DWIN32 -D_WIN32 -D_WINDOWS -DCOMPILER_MSVC -DCOMPILER_MSVC64 -DPLATFORM_64BITS -DX64BITS -DNDEBUG \
    -D_CRT_SECURE_NO_WARNINGS -D_CRT_NONSTDC_NO_DEPRECATE -DNOMINMAX \
    -DSRL_WIN_GETRENDERCONTEXT_SLOT="${SRL_WIN_GETRENDERCONTEXT_SLOT:-98}" \
    -DSRL_WIN_READPIXELS_SLOT="${SRL_WIN_READPIXELS_SLOT:-101}" \
    -I"$mms\\core" -I"$mms\\core\\sourcehook" \
    -I"$hl2\\public" -I"$hl2\\public\\engine" -I"$hl2\\public\\game\\server" -I"$hl2\\public\\tier0" -I"$hl2\\public\\tier1" \
    "$(cygpath -w "$here/srl_tickrate.cpp")" \
    -Fe:srl_tickrate.dll -link -NODEFAULTLIB:libcmtd psapi.lib
cp srl_tickrate.dll "$out/srl_tickrate.dll"
echo "built $out/srl_tickrate.dll"

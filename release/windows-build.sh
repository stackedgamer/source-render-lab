#!/bin/bash
# Builds the Windows programs on Linux (docs/release.md): the app, srl-render,
# srl-edit and the capture layer (cargo-xwin), the clock (srl_clock.dll) and
# srl_tickrate.dll for CS:S (clang-cl against Microsoft's SDK, which cargo-xwin
# downloads). Everything big goes to SRL_WIN_BUILD (a folder on a roomy disk).
# Usage: SRL_WIN_BUILD=<folder> release/windows-build.sh
set -eu
here=$(cd "$(dirname "$0")/.." && pwd)
w=${SRL_WIN_BUILD:?set SRL_WIN_BUILD to the folder holding llvm/, tools/ (cargo-xwin) and the SDK}
export PATH="$w/llvm/bin:$w/tools/bin:$PATH" XWIN_CACHE_DIR="$w/xwin" XWIN_ACCEPT_LICENSE=1 CARGO_TARGET_DIR="$w/target"
# The C runtime inside the programs: nothing to install on a fresh Windows (no VCRUNTIME140.dll).
# The build machine's folders out of the programs' recorded source paths (the download holds nothing personal).
cargo_home=${CARGO_HOME:-$HOME/.cargo}
export CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS="-C target-feature=+crt-static --remap-path-prefix=$cargo_home=/cargo --remap-path-prefix=$here=/srl --remap-path-prefix=$w=/build -C link-arg=/PDBALTPATH:%_PDB%"
cd "$here"
cargo xwin build --profile dist --target x86_64-pc-windows-msvc

# The SDK as cargo-xwin unpacked it.
sdk="$w/xwin/xwin"
inc=(-imsvc "$sdk/crt/include" -imsvc "$sdk/sdk/include/ucrt" -imsvc "$sdk/sdk/include/um" -imsvc "$sdk/sdk/include/shared")
lib=(-libpath:"$sdk/crt/lib/x86_64" -libpath:"$sdk/sdk/lib/um/x86_64" -libpath:"$sdk/sdk/lib/ucrt/x86_64")
out="$w/target/x86_64-pc-windows-msvc/dist"

# The clock (as clock/build-windows.sh, without MSVC's c11atomics switch: clang has C11 atomics).
clang-cl --target=x86_64-pc-windows-msvc -fuse-ld=lld-link -nologo -LD -O2 -MT -W3 -std:c17 \
    -D_CRT_SECURE_NO_WARNINGS "${inc[@]}" clock/srl_clock.c -Fe"$out/srl_clock.dll" -Fo"$out/srl_clock.obj" \
    -link "${lib[@]}" kernel32.lib user32.lib ws2_32.lib

# srl_tickrate for CS:S (as tickrate/build-windows.sh css). __restrict off: the SDK's
# bitbuf.h puts it on a definition but not its declaration, which MSVC lets by and clang doesn't.
mms=downloads/sdk/metamod-source
hl2=downloads/sdk/hl2sdk-css
# The material system's headers (the plain frame) bring in ssemath.h, whose
# four SubFloat/SubInt read MSVC's __m128 fields, which clang lacks: a copy
# taking their other (POSIX) way, ahead of the SDK's on the include path.
shim="$w/sdk-clang"
mkdir -p "$shim/mathlib"
sed 's/^#ifndef POSIX$/#if !defined(POSIX) \&\& !defined(__clang__)/' "$hl2/public/mathlib/ssemath.h" >"$shim/mathlib/ssemath.h"
clang-cl --target=x86_64-pc-windows-msvc -fuse-ld=lld-link -nologo -LD -O2 -MT -EHs-c- -GR- -w -std:c++14 \
    -Zc:threadSafeInit- -fms-compatibility -D__restrict= -DSOURCE_ENGINE=6 -DSE_CSS=6 -DSE_DOTA=99 \
    -DWIN32 -D_WIN32 -D_WINDOWS -DCOMPILER_MSVC -DCOMPILER_MSVC64 -DPLATFORM_64BITS -DX64BITS -DNDEBUG \
    -D_CRT_SECURE_NO_WARNINGS -D_CRT_NONSTDC_NO_DEPRECATE -DNOMINMAX \
    -DSRL_WIN_GETRENDERCONTEXT_SLOT=98 -DSRL_WIN_READPIXELS_SLOT=101 \
    "${inc[@]}" -I"$mms/core" -I"$mms/core/sourcehook" -I"$shim" \
    -I"$hl2/public" -I"$hl2/public/engine" -I"$hl2/public/game/server" -I"$hl2/public/tier0" -I"$hl2/public/tier1" \
    tickrate/srl_tickrate.cpp -Fe"$out/srl_tickrate.dll" -Fo"$out/srl_tickrate.obj" \
    -link "${lib[@]}" -NODEFAULTLIB:libcmtd psapi.lib
echo "built into $out"

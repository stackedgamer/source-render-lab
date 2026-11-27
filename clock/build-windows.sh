#!/bin/bash
# Builds clock/srl_clock.dll, the Windows game-time clock (clock/srl_clock.c with
# clock/srl_clock_win.h), with MSVC. Run from Git Bash after
# `source win-tools/env.sh`. The capture layer loads it (SRL_CLOCK_LIB, set by
# the runner) in a game started with -insecure.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$here/../target/clock"
cd "$here/../target/clock"
cl -nologo -LD -O2 -MT -W3 -std:c17 -experimental:c11atomics -D_CRT_SECURE_NO_WARNINGS \
    "$(cygpath -w "$here/srl_clock.c")" -Fe:srl_clock.dll -link kernel32.lib user32.lib ws2_32.lib
cp srl_clock.dll "$here/srl_clock.dll"
echo "built $here/srl_clock.dll"

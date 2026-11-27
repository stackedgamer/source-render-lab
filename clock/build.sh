#!/bin/sh
# Builds clock/srl_clock.so, the Linux game-time clock the runner preloads into the game.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
"${CC:-gcc}" -O2 -Wall -shared -fPIC -o "${SRL_BUILD_OUT:-$here}/srl_clock.so" "$here/srl_clock.c" -lm -ldl

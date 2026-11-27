#!/bin/sh
# Builds clock/srl_clock.so, the Linux game-time clock the runner preloads into the game.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
gcc -O2 -Wall -shared -fPIC -o "$here/srl_clock.so" "$here/srl_clock.c" -lm -ldl

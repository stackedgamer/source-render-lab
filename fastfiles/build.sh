#!/bin/sh
# Builds fastfiles/srl_fastfiles.so, which the runner preloads into the game on Linux.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
gcc -O2 -Wall -Wextra -shared -fPIC -fvisibility=hidden -o "$here/srl_fastfiles.so" "$here/srl_fastfiles.c" "$here/srl_no_steam_server.c" -ldl -lpthread

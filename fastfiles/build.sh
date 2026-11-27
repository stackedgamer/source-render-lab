#!/bin/sh
# Builds fastfiles/srl_fastfiles.so, which the runner preloads into the game on Linux.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
"${CC:-gcc}" -O2 -Wall -Wextra -shared -fPIC -fvisibility=hidden -o "${SRL_BUILD_OUT:-$here}/srl_fastfiles.so" "$here/srl_fastfiles.c" "$here/srl_no_steam_server.c" -ldl -lpthread

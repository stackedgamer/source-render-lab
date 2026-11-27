#!/bin/sh
# Compiles srl_replay.sp with the game folder's SourceMod compiler into its plugins folder.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
sm="$here/../css/cstrike/addons/sourcemod"
"$sm/scripting/spcomp64" "$here/srl_replay.sp" -i"$sm/scripting/include" -o"$sm/plugins/srl_replay.smx"

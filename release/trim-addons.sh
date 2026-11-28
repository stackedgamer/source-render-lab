#!/bin/bash
# Leaves only the Metamod and SourceMod files the game loads in a download's addons folder (docs/release.md).
# The game is 64-bit, and both pick their hl2dm build (they guess the engine: docs/game-folder.md); CS:S's own
# builds stay in case the guess ever names it. SourceMod's 64-bit loader sits among its 32-bit files.
# Usage: release/trim-addons.sh <addons folder>
set -eu
a=${1:?usage: $0 <addons folder>}
find "$a/metamod/bin" "$a/sourcemod/bin" "$a/sourcemod/extensions" -maxdepth 1 -type f \
    \( -name '*.so' -o -name '*.dll' \) ! -name 'sourcemod_mm.x64.*' -delete
find "$a/metamod" "$a/sourcemod" -type f \( -name '*.2.*.so' -o -name '*.2.*.dll' \) \
    ! -name '*.2.hl2dm.*' ! -name '*.2.css.*' -delete
# Databases other than SQLite (SourceMod's default), TF2's game extension.
rm -f "$a"/sourcemod/extensions/x64/dbi.mysql.ext.* "$a"/sourcemod/extensions/x64/dbi.pgsql.ext.* \
    "$a"/sourcemod/extensions/x64/game.tf2.ext.*

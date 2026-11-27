#!/bin/bash
# Renders a replay in hash mode (srl-render render; docs/testing.md) under a label, for comparing.
# Usage: measure/hashrun.sh <label> <replay> [seconds]; extra settings via the environment.
here=$(cd "$(dirname "$0")/.." && pwd)
mkdir -p "$here/out/hash"
SRL_RENDER_HASH=1 CSS_W=${CSS_W:-1920} CSS_H=${CSS_H:-1080} "$here/target/release/srl-render" render "$2" "$here/out/hash/$1.mkv" ${3:-} 2>&1 \
    | grep -a 'recorded in\|wrote' 
grep -a 'srl-capture\] done' "$here/out/render.log" | sed 's/Game thread.*//'

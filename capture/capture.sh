#!/bin/sh
# Runs a Vulkan program with the capture layer enabled.
# Usage: SRL_CAPTURE_OUT=out/test.mkv ./capture.sh <program> [args...]
here=$(cd "$(dirname "$0")" && pwd)
export VK_ADD_LAYER_PATH="$here/manifest/linux${VK_ADD_LAYER_PATH:+:$VK_ADD_LAYER_PATH}"
export VK_LOADER_LAYERS_ENABLE="VK_LAYER_SRL_capture${VK_LOADER_LAYERS_ENABLE:+,$VK_LOADER_LAYERS_ENABLE}"
exec "$@"

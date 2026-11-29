#!/bin/bash
# Builds the Linux programs and game-side libraries for the download (docs/release.md) against glibc 2.31, so they
# run on any desktop Linux from about 2020 on, not only on systems as new as the build machine. Zig stands in for the
# C compiler and linker (cargo-zigbuild for Rust). Everything goes into SRL_LINUX_BUILD; the project's own target/
# and game folder are left alone.
# Usage: SRL_LINUX_BUILD=<folder> release/linux-build.sh   (SRL_GITHUB_REPO=owner/name for a release build)
set -eu
here=$(cd "$(dirname "$0")/.." && pwd)
l=${SRL_LINUX_BUILD:?set SRL_LINUX_BUILD to the build folder (docs/release.md)}
l=$(cd "$l" && pwd)
glibc=2.31
target=x86_64-unknown-linux-gnu
export PATH="$l/tools/zig:$l/tools/bin:$PATH"
command -v zig > /dev/null && command -v cargo-zigbuild > /dev/null || { echo "linux-build: zig or cargo-zigbuild missing in $l/tools (docs/release.md)"; exit 1; }

# One-word compilers for the game-side build scripts, which take CC, CXX and SRL_BUILD_OUT.
mkdir -p "$l/tools/cc"
# The build machine's folders out of the recorded source paths (the download holds nothing personal).
maps="-ffile-prefix-map=$l=/build -ffile-prefix-map=$here=/srl"
printf '#!/bin/sh\nexec zig cc -target x86_64-linux-gnu.%s %s "$@"\n' "$glibc" "$maps" > "$l/tools/cc/cc"
printf '#!/bin/sh\nexec zig c++ -target x86_64-linux-gnu.%s %s "$@"\n' "$glibc" "$maps" > "$l/tools/cc/c++"
chmod +x "$l/tools/cc/cc" "$l/tools/cc/c++"

cd "$here"
cargo_home=${CARGO_HOME:-$HOME/.cargo}
export CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="--remap-path-prefix=$cargo_home=/cargo --remap-path-prefix=$here=/srl --remap-path-prefix=$l=/build"
CARGO_TARGET_DIR="$l/target" cargo zigbuild --profile dist --target "$target.$glibc" \
    -p srl-render-app -p runner -p editor -p capture --bins --lib

out="$l/game"
mkdir -p "$out"
CC="$l/tools/cc/cc" SRL_BUILD_OUT="$out" clock/build.sh
CC="$l/tools/cc/cc" SRL_BUILD_OUT="$out" fastfiles/build.sh
CXX="$l/tools/cc/c++" SRL_BUILD_OUT="$out" tickrate/build.sh css

# Nothing may need a newer glibc than the one built for.
bin="$l/target/$target/dist"
newest=$(for f in "$bin"/srl-render-app "$bin"/srl-render "$bin"/srl-edit "$bin"/libsrl_capture_layer.so "$out"/*.so; do
    objdump -T "$f" | grep -o 'GLIBC_[0-9.]*'
done | sort -Vu | tail -1)
[ "$newest" = "GLIBC_$glibc" ] || [ "$(printf '%s\n' "$newest" "GLIBC_$glibc" | sort -V | tail -1)" = "GLIBC_$glibc" ] ||
    { echo "linux-build: something needs $newest, newer than $glibc"; exit 1; }
echo "linux-build: done ($bin, $out); nothing needs a glibc newer than $glibc"

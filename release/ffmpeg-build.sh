#!/bin/bash
# Builds the ffmpeg the downloads carry (docs/release.md): FFmpeg's own codecs, formats and filters with only the
# outside libraries the app uses (x264, x265, dav1d, NVENC/NVDEC, AMF, QSV, VAAPI on Linux), shared, so ffmpeg and
# ffprobe use one copy of the libraries. Linux against glibc 2.31 with Zig, Windows with llvm-mingw, both on Linux
# without Docker. Sources and tools are pinned (commits, checksums); the versions follow BtbN's FFmpeg-Builds.
# Usage: SRL_LINUX_BUILD=<folder> release/ffmpeg-build.sh linux | SRL_WIN_BUILD=<folder> release/ffmpeg-build.sh windows
# Writes <folder>/dl/ffmpeg/srl-ffmpeg/{bin,lib,LICENSE.txt}; works in <folder>/ffmpeg-work (about 2 GB).
set -eu
trap 'echo "ffmpeg-build: failed (line $LINENO)"' ERR
here=$(cd "$(dirname "$0")/.." && pwd)
os=${1:?usage: $0 linux|windows}
case $os in
    linux) b=${SRL_LINUX_BUILD:?set SRL_LINUX_BUILD (docs/release.md)} ;;
    windows) b=${SRL_WIN_BUILD:?set SRL_WIN_BUILD (docs/release.md)} ;;
    *) echo "usage: $0 linux|windows"; exit 1 ;;
esac
b=$(cd "$b" && pwd)
w="$b/ffmpeg-work"
tools="$w/tools" src="$w/src" build="$w/build" prefix="$w/prefix"
jobs=4
mkdir -p "$tools/bin" "$src" "$build" "$prefix"
export PATH="$tools/bin:$PATH"

# --- Sources: each at a fixed commit (git checks the content against it).
# name repository commit; ffmpeg's is on its release/8.1 branch, after the n8.1.3 release (in its version).
ffmpeg_release=n8.1.3
sources_common="
ffmpeg https://github.com/FFmpeg/FFmpeg.git 8524289d26289716f667e3386378a02c69272332
x264 https://code.videolan.org/videolan/x264.git 0480cb05fa188d37ae87e8f4fd8f1aea3711f7ee
x265 https://github.com/Multicorewareinc/x265.git 217c4f9b88a06513afb7ea44d55b832d6618f80c
dav1d https://code.videolan.org/videolan/dav1d.git 6c7bee685677fd997a431302be4fea8ea4017606
zlib https://github.com/madler/zlib.git 99623ef7097352da7993ba614161fd6a311e046e
ffnvcodec https://github.com/FFmpeg/nv-codec-headers.git ced4f8eba3ba5dd431932cba17928f0dffdaeb2b
amf https://github.com/GPUOpen-LibrariesAndSDKs/AMF.git 57ee0cfb0e1a08d9041f77435653794c1b012be0
libvpl https://github.com/intel/libvpl.git 412c5cffe3022d5ebb8a955c3b30afe7bd2e3929"
sources_linux="
libdrm https://gitlab.freedesktop.org/mesa/drm.git 33fab8cbca7f7581e955a675597d14412702edc4
libva https://github.com/intel/libva.git f052e984e0c8bf10784198cc311b23c567b1367f
implib https://github.com/yugr/Implib.so.git a3e167cf978a5b8a38ec0f710d8c4331e8dcdd9a"

fetch_git() { # name repo commit
    local d="$src/$1"
    if [ "$(git -C "$d" rev-parse HEAD 2>/dev/null)" != "$3" ]; then
        rm -rf "$d" && git init -q "$d"
        # AMF's repository carries hundreds of MB of samples and binaries: only its headers are needed.
        [ "$1" = amf ] && git -C "$d" sparse-checkout set --no-cone /amf/public/include
        git -C "$d" fetch -q --depth 1 --filter=blob:none "$2" "$3"
        git -C "$d" -c advice.detachedHead=false checkout -q FETCH_HEAD
    fi
    [ "$(git -C "$d" rev-parse HEAD)" = "$3" ] || { echo "ffmpeg-build: $1 is not at $3"; exit 1; }
}

fetch_file() { # url sha256 file
    [ -f "$3" ] && echo "$2  $3" | sha256sum -c --quiet 2>/dev/null && return
    curl -fsSL -o "$3.part" "$1"
    echo "$2  $3.part" | sha256sum -c --quiet || { echo "ffmpeg-build: $1 has the wrong checksum"; exit 1; }
    mv "$3.part" "$3"
}

# --- Tools that run on the build machine, all inside the work folder.
host_tools() {
    local dl="$tools/dl"
    mkdir -p "$dl"
    if [ ! -x "$tools/bin/nasm" ]; then
        fetch_file https://www.nasm.us/pub/nasm/releasebuilds/2.16.03/nasm-2.16.03.tar.xz \
            1412a1c760bbd05db026b6c0d1657affd6631cd0a63cddb6f73cc6d4aa616148 "$dl/nasm.tar.xz"
        rm -rf "$tools/nasm-src" && mkdir "$tools/nasm-src" && tar -xJf "$dl/nasm.tar.xz" -C "$tools/nasm-src" --strip-components=1
        (cd "$tools/nasm-src" && ./configure -q --prefix="$tools" && make -s -j$jobs nasm && cp nasm "$tools/bin/")
    fi
    if [ ! -x "$tools/cmake/bin/cmake" ]; then
        fetch_file https://github.com/Kitware/CMake/releases/download/v3.31.12/cmake-3.31.12-linux-x86_64.tar.gz \
            0dc2e9a6860f06bf10bd8fadc03e35d9eeb4df46e33763a7e480e987758f385c "$dl/cmake.tar.gz"
        rm -rf "$tools/cmake" && mkdir "$tools/cmake" && tar -xzf "$dl/cmake.tar.gz" -C "$tools/cmake" --strip-components=1
    fi
    ln -sf ../cmake/bin/cmake "$tools/bin/cmake"
    if [ ! -x "$tools/bin/ninja" ]; then
        fetch_file https://github.com/ninja-build/ninja/releases/download/v1.13.2/ninja-linux.zip \
            5749cbc4e668273514150a80e387a957f933c6ed3f5f11e03fb30955e2bbead6 "$dl/ninja.zip"
        unzip -qo "$dl/ninja.zip" -d "$tools/bin"
    fi
    if [ ! -f "$tools/meson/meson.py" ]; then
        fetch_file https://github.com/mesonbuild/meson/releases/download/1.12.1/meson-1.12.1.tar.gz \
            ab0a6ca09f8ef70c564c8241fb5a23957886a0b53fb58412b5e07eaf07dba743 "$dl/meson.tar.gz"
        rm -rf "$tools/meson" && mkdir "$tools/meson" && tar -xzf "$dl/meson.tar.gz" -C "$tools/meson" --strip-components=1
    fi
    printf '#!/bin/sh\nexec python3 -I "%s" "$@"\n' "$tools/meson/meson.py" > "$tools/bin/meson"
    chmod +x "$tools/bin/meson"
}

# --- The compilers, as one-word commands on PATH: the build folder's paths stay out of ffmpeg's recorded
# configuration (ffmpeg -buildconf) and, mapped to /ffbuild, out of the programs.
maps="-ffile-prefix-map=$w=/ffbuild -ffile-prefix-map=$b=/build"
toolchain() {
    local t="$tools/bin"
    if [ $os = linux ]; then
        local zig="$b/tools/zig/zig"
        [ -x "$zig" ] || { echo "ffmpeg-build: Zig missing in $b/tools/zig (docs/release.md)"; exit 1; }
        # Zig's caches on the build folder's disk, not in the home folder.
        export ZIG_GLOBAL_CACHE_DIR="$w/zig-cache" ZIG_LOCAL_CACHE_DIR="$w/zig-cache"
        # Zig builds without -O as debug, with sanitizers: off, whatever the build system passes.
        local base="-target x86_64-linux-gnu.2.31 -fno-sanitize=all $maps -I$prefix/include"
        printf '#!/bin/sh\nexec "%s" cc %s "$@"\n' "$zig" "$base" > "$t/srl-cc"
        printf '#!/bin/sh\nexec "%s" c++ %s "$@"\n' "$zig" "$base" > "$t/srl-c++"
        printf '#!/bin/sh\nexec "%s" %s "$@"\n' "$zig" ar > "$t/srl-ar"
        printf '#!/bin/sh\nexec "%s" %s "$@"\n' "$zig" ranlib > "$t/srl-ranlib"
        printf '#!/bin/sh\nexec nm "$@"\n' > "$t/srl-nm"
        printf '#!/bin/sh\nexec strip "$@"\n' > "$t/srl-strip"
        printf '#!/bin/sh\nexec strings "$@"\n' > "$t/srl-strings"
        cross_system=linux
    else
        local m="$tools/llvm-mingw"
        if [ ! -x "$m/bin/x86_64-w64-mingw32-clang" ]; then
            fetch_file https://github.com/mstorsjo/llvm-mingw/releases/download/20261117/llvm-mingw-20261117-ucrt-ubuntu-22.04-x86_64.tar.xz \
                e7a15a49a2ea95e9f3d8a9d0cfabe5052a4b10fb4777cc54de5a8c27b64bb701 "$tools/dl/llvm-mingw.tar.xz"
            rm -rf "$m" && mkdir "$m" && tar -xJf "$tools/dl/llvm-mingw.tar.xz" -C "$m" --strip-components=1
        fi
        local base="$maps -I$prefix/include"
        # The C++ and unwind runtimes inside the DLLs, as BtbN's are: nothing to ship beside them.
        printf '#!/bin/sh\nexec "%s" %s "$@"\n' "$m/bin/x86_64-w64-mingw32-clang" "$base" > "$t/srl-cc"
        printf '#!/bin/sh\nexec "%s" %s -static-libstdc++ "$@"\n' "$m/bin/x86_64-w64-mingw32-clang++" "$base" > "$t/srl-c++"
        for x in ar ranlib nm strip objdump dlltool strings; do
            printf '#!/bin/sh\nexec "%s" "$@"\n' "$m/bin/llvm-$x" > "$t/srl-$x"
        done
        printf '#!/bin/sh\nexec "%s" "$@"\n' "$m/bin/x86_64-w64-mingw32-windres" > "$t/srl-windres"
        cross_system=windows
    fi
    # ffmpeg's CUDA filters (scale_cuda and others) are compiled to PTX by a clang with the NVPTX target, which
    # Zig and llvm-mingw lack: LLVM's own, as the Windows build uses (docs/release.md).
    local clang=${SRL_CLANG:-${SRL_WIN_BUILD:-$b}/llvm/bin/clang}
    [ -x "$clang" ] || { echo "ffmpeg-build: no clang for the CUDA filters at $clang (set SRL_CLANG or SRL_WIN_BUILD)"; exit 1; }
    printf '#!/bin/sh\nexec "%s" %s "$@"\n' "$clang" "$maps" > "$t/srl-nvcc"
    chmod +x "$t"/srl-*
    export PKG_CONFIG_LIBDIR="$prefix/lib/pkgconfig" PKG_CONFIG_PATH=""
    cat > "$w/cross-$os.meson" <<EOF
[binaries]
c = 'srl-cc'
cpp = 'srl-c++'
ar = 'srl-ar'
strip = 'srl-strip'
pkg-config = 'pkg-config'
$( [ $os = windows ] && echo "windres = 'srl-windres'" )
[host_machine]
system = '$cross_system'
cpu_family = 'x86_64'
cpu = 'x86_64'
endian = 'little'
EOF
    cat > "$w/cross-$os.cmake" <<EOF
set(CMAKE_SYSTEM_NAME $( [ $os = linux ] && echo Linux || echo Windows ))
set(CMAKE_SYSTEM_PROCESSOR x86_64)
set(CMAKE_C_COMPILER srl-cc)
set(CMAKE_CXX_COMPILER srl-c++)
set(CMAKE_AR $t/srl-ar)
set(CMAKE_RANLIB $t/srl-ranlib)
$( [ $os = windows ] && echo "set(CMAKE_RC_COMPILER $t/srl-windres)" )
set(CMAKE_FIND_ROOT_PATH $prefix)
set(CMAKE_FIND_ROOT_PATH_MODE_PROGRAM NEVER)
set(CMAKE_FIND_ROOT_PATH_MODE_LIBRARY ONLY)
set(CMAKE_FIND_ROOT_PATH_MODE_INCLUDE ONLY)
set(CMAKE_POSITION_INDEPENDENT_CODE ON)
EOF
}

host=$( [ $os = linux ] && echo x86_64-linux-gnu || echo x86_64-w64-mingw32 )
fresh() { rm -rf "$build/$1" && cp -r "$src/$1" "$build/$1" && rm -rf "$build/$1/.git"; }
built() { [ -f "$build/$1.done" ]; }
done_() { touch "$build/$1.done"; }

source "$here/release/ffmpeg-libs.sh"

# --- ffmpeg: every built-in codec, format, filter and device; of the outside libraries only these.
build_ffmpeg() {
    local o="$build/ffmpeg-out" stage="$build/ffmpeg-install"
    local c=(--prefix=/ffbuild --pkg-config=pkg-config --pkg-config-flags=--static --enable-cross-compile --arch=x86_64
        --cross-prefix=srl- --cc=srl-cc --cxx=srl-c++
        --enable-gpl --enable-version3 --disable-debug --enable-shared --disable-static --disable-ffplay --disable-doc
        --enable-zlib --enable-libdav1d --enable-libx264 --enable-libx265
        --enable-ffnvcodec --enable-cuda-llvm --nvcc=srl-nvcc --enable-amf --enable-libvpl)
    if [ $os = linux ]; then
        # $ORIGIN escaped for configure, make and the shell in turn.
        c+=(--target-os=linux --enable-iconv --enable-libdrm --enable-vaapi
            '--extra-ldexeflags=-Wl,-rpath,\\\$\$ORIGIN/../lib')
    else
        c+=(--target-os=mingw32 --enable-schannel)
    fi
    # Configured afresh when the source, the options or a library changed; else make redoes only what changed.
    local key
    key="$(git -C "$src/ffmpeg" rev-parse HEAD) ${c[*]} $(stat -c %Y "$build"/*.done | tr '\n' ' ')"
    if [ "$(cat "$o/srl-configured" 2> /dev/null)" != "$key" ]; then
        rm -rf "$o" && mkdir -p "$o"
        (cd "$o" && "$src/ffmpeg/configure" "${c[@]}" > configure.log) || { tail -30 "$o/ffbuild/config.log"; exit 1; }
        # Zig's glibc 2.31 has sysctl() but not its header (gone from newer glibc); Linux needs neither.
        [ $os = linux ] && sed -i 's/^#define HAVE_SYSCTL 1$/#define HAVE_SYSCTL 0/' "$o/config.h"
        echo "$key" > "$o/srl-configured"
    fi
    rm -rf "$stage"
    # The version it reports: the release before the commit, and the commit (a shallow fetch has no tags).
    local rev
    rev="$ffmpeg_release-g$(git -C "$src/ffmpeg" rev-parse --short=10 HEAD)"
    make -s -C "$o" -j$jobs REVISION="$rev" > /dev/null
    make -s -C "$o" install REVISION="$rev" DESTDIR="$stage" > /dev/null

    local out="$b/dl/ffmpeg/srl-ffmpeg"
    rm -rf "$out" && mkdir -p "$out/bin"
    if [ $os = linux ]; then
        mkdir -p "$out/lib"
        cp "$stage"/ffbuild/bin/ffmpeg "$stage"/ffbuild/bin/ffprobe "$out/bin/"
        # The libraries by the names the programs ask for.
        for f in "$stage"/ffbuild/lib/lib*.so.*; do [[ $f =~ \.so\.[0-9]+$ ]] && cp -L "$f" "$out/lib/"; done
        strip "$out"/bin/* && strip --strip-unneeded "$out"/lib/*
        # RPATH, not RUNPATH (Zig's linker only writes RUNPATH): the libraries beside ffmpeg win over any
        # LD_LIBRARY_PATH, as in BtbN's build. The same entry, its tag changed.
        python3 -I - "$out"/bin/ffmpeg "$out"/bin/ffprobe <<'EOF'
import struct, sys
for path in sys.argv[1:]:
    b = bytearray(open(path, 'rb').read())
    phoff, = struct.unpack_from('<Q', b, 0x20)
    phentsize, phnum = struct.unpack_from('<HH', b, 0x36)
    for i in range(phnum):
        p_type, _, p_offset = struct.unpack_from('<IIQ', b, phoff + i * phentsize)
        if p_type != 2:  # PT_DYNAMIC
            continue
        o = p_offset
        while struct.unpack_from('<q', b, o)[0] != 0:
            if struct.unpack_from('<q', b, o)[0] == 29:  # DT_RUNPATH to DT_RPATH
                struct.pack_into('<q', b, o, 15)
            o += 16
    open(path, 'wb').write(b)
EOF
        readelf -d "$out/bin/ffmpeg" | grep -q 'RPATH.*\[\$ORIGIN/../lib\]' || { echo "ffmpeg-build: ffmpeg's RPATH is wrong"; exit 1; }
        # Nothing may need a newer glibc than the rest of the download (linux-build.sh).
        local newest
        newest=$(objdump -T "$out"/bin/* "$out"/lib/* | grep -o 'GLIBC_[0-9.]*' | sort -Vu | tail -1)
        [ "$(printf '%s\n' "$newest" GLIBC_2.31 | sort -V | tail -1)" = GLIBC_2.31 ] ||
            { echo "ffmpeg-build: ffmpeg needs $newest, newer than 2.31"; exit 1; }
    else
        cp "$stage"/ffbuild/bin/ffmpeg.exe "$stage"/ffbuild/bin/ffprobe.exe "$stage"/ffbuild/bin/*.dll "$out/bin/"
        srl-strip "$out"/bin/*
        # Only Windows' own DLLs and each other: nothing else to ship.
        local extra
        extra=$(for f in "$out"/bin/*; do srl-objdump -p "$f" | awk '/DLL Name/ {print $3}'; done | sort -u |
            grep -viE '^(api-ms-win-.*|kernel32|user32|advapi32|bcrypt|ole32|oleaut32|shell32|shlwapi|gdi32|ws2_32|secur32|crypt32|ncrypt|avicap32|(av|sw)[a-z]+-[0-9]+)\.dll$' || true)
        [ -z "$extra" ] || { echo "ffmpeg-build: needs DLLs Windows doesn't have: $extra"; exit 1; }
    fi
    cp "$src/ffmpeg/COPYING.GPLv3" "$out/LICENSE.txt"
    echo "ffmpeg-build: wrote $out ($(du -sh "$out" | cut -f1))"
}

host_tools
toolchain
echo "$sources_common" $( [ $os = linux ] && echo "$sources_linux" ) | xargs -n3 | while read -r n r c; do fetch_git "$n" "$r" "$c"; done
build_libs
build_ffmpeg

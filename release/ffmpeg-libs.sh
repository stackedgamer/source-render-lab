# The outside libraries ffmpeg-build.sh builds ffmpeg with, as static libraries in $prefix (sourced by it).
# Each step is skipped when done; delete <work>/build/<name>.done to build one again. Logs: <work>/build/<name>.log.

lib_zlib() {
    fresh zlib && cd "$build/zlib"
    # -fPIC: it ends up inside ffmpeg's shared libraries.
    CC=srl-cc AR=srl-ar RANLIB=srl-ranlib CHOST=$host CFLAGS="-O2 -fPIC" ./configure --static --prefix="$prefix"
    make -s -j$jobs install
}

lib_x264() {
    fresh x264 && cd "$build/x264"
    CC=srl-cc ./configure --host=$host --cross-prefix=srl- --prefix="$prefix" \
        --disable-cli --enable-static --enable-pic --disable-lavf --disable-swscale
    make -s -j$jobs && make -s install
}

# 8-, 10- and 12-bit in one library, as BtbN's (the app encodes 10-bit HEVC).
lib_x265() {
    fresh x265 && cd "$build/x265"
    sed -i '1i#include <cstdint>' source/dynamicHDR10/json11/json11.cpp
    local c=(-G Ninja -DCMAKE_TOOLCHAIN_FILE="$w/cross-$os.cmake" -DCMAKE_BUILD_TYPE=Release -DCMAKE_INSTALL_PREFIX="$prefix"
        -DENABLE_SHARED=OFF -DENABLE_CLI=OFF -DCMAKE_ASM_NASM_FLAGS=-w-macro-params-legacy -DENABLE_ALPHA=ON -Wno-dev)
    cmake "${c[@]}" -DHIGH_BIT_DEPTH=ON -DEXPORT_C_API=OFF -DENABLE_HDR10_PLUS=ON -DMAIN12=ON -S source -B 12bit
    cmake "${c[@]}" -DHIGH_BIT_DEPTH=ON -DEXPORT_C_API=OFF -DENABLE_HDR10_PLUS=ON -S source -B 10bit
    ninja -C 12bit -j$jobs && ninja -C 10bit -j$jobs
    mkdir -p 8bit && cp 12bit/libx265.a 8bit/libx265_main12.a && cp 10bit/libx265.a 8bit/libx265_main10.a
    cmake "${c[@]}" -DEXTRA_LIB="x265_main10.a;x265_main12.a" -DEXTRA_LINK_FLAGS=-L. -DLINKED_10BIT=ON -DLINKED_12BIT=ON \
        -S source -B 8bit
    ninja -C 8bit -j$jobs
    cd 8bit && mv libx265.a libx265_main.a
    printf 'CREATE libx265.a\nADDLIB libx265_main.a\nADDLIB libx265_main10.a\nADDLIB libx265_main12.a\nSAVE\nEND\n' | srl-ar -M
    ninja install
    cxx_runtime x265
}

lib_dav1d() {
    fresh dav1d && cd "$build/dav1d"
    meson setup --cross-file="$w/cross-$os.meson" --prefix="$prefix" --libdir=lib --buildtype=release \
        --default-library=static -Denable_tools=false -Denable_tests=false out
    ninja -C out -j$jobs && ninja -C out install
}

lib_ffnvcodec() {
    make -s -C "$src/ffnvcodec" PREFIX="$prefix" install
}

lib_amf() {
    rm -rf "$prefix/include/AMF" && cp -r "$src/amf/amf/public/include" "$prefix/include/AMF"
}

lib_libvpl() {
    fresh libvpl && cd "$build/libvpl"
    sed -i 's/^#if _MSC_VER < 1400$/#if defined(_MSC_VER) \&\& _MSC_VER < 1400/' libvpl/src/windows/mfx_dispatcher_defs.h
    # Its runtime search list holds the install folder: /ffbuild/prefix, as in BtbN's, not the build folder.
    cmake -G Ninja -DCMAKE_TOOLCHAIN_FILE="$w/cross-$os.cmake" -DCMAKE_BUILD_TYPE=Release -DCMAKE_INSTALL_PREFIX=/ffbuild/prefix \
        -DCMAKE_INSTALL_LIBDIR=lib -DBUILD_DISPATCHER=ON -DBUILD_DEV=ON -DBUILD_PREVIEW=OFF -DBUILD_TOOLS=OFF \
        -DBUILD_TOOLS_ONEVPL_EXPERIMENTAL=OFF -DINSTALL_EXAMPLE_CODE=OFF -DBUILD_SHARED_LIBS=OFF -DBUILD_TESTS=OFF \
        -Wno-dev -S . -B out
    ninja -C out -j$jobs && DESTDIR="$build/libvpl/dest" ninja -C out install
    rm -rf "$build/libvpl/dest/ffbuild/prefix/"{etc,share}
    cp -r "$build/libvpl/dest/ffbuild/prefix/." "$prefix/"
    cxx_runtime vpl
}

# libva and libdrm (Linux): built shared only for their list of functions; ffmpeg gets small stand-ins (Implib.so)
# that open the system's own libva.so.2 and libdrm.so.2 the first time VAAPI is used, as BtbN's do. So ffmpeg
# starts on a system without them, and uses the drivers that system has.
implib() { # library.so.N archive.a
    local t="$build/implib-$(basename "$1")"
    rm -rf "$t" && mkdir -p "$t"
    python3 -I "$src/implib/implib-gen.py" --target x86_64-linux-gnu --dlopen --lazy-load --outdir "$t" "$1"
    local f
    for f in "$t"/*.tramp.S "$t"/*.init.c; do srl-cc -O2 -fPIC -Wa,--noexecstack -DIMPLIB_HIDDEN_SHIMS -c "$f" -o "$f.o"; done
    rm -f "$2" && srl-ar -rcs "$2" "$t"/*.o
}

lib_libdrm() {
    fresh libdrm && cd "$build/libdrm"
    meson setup --cross-file="$w/cross-$os.meson" --prefix="$prefix" --libdir=lib --buildtype=release \
        --default-library=shared -Dudev=false -Dtests=false -Dman-pages=disabled -Dvalgrind=disabled -Dcairo-tests=disabled \
        -Dintel=disabled -Dradeon=disabled -Damdgpu=disabled -Dnouveau=disabled -Dvmwgfx=disabled -Domap=disabled \
        -Dexynos=disabled -Dtegra=disabled -Dvc4=disabled -Detnaviv=disabled out
    ninja -C out -j$jobs && ninja -C out install
}

lib_libva() {
    fresh libva && cd "$build/libva"
    meson setup --cross-file="$w/cross-$os.meson" --prefix="$prefix" --libdir=lib --buildtype=release \
        --default-library=shared -Denable_docs=false -Ddisable_drm=false -Dwith_x11=no -Dwith_glx=no -Dwith_wayland=no \
        out
    ninja -C out -j$jobs && ninja -C out install
    # The stand-ins once libva is linked against the real libdrm (else it would carry the stand-in's own functions).
    local l
    for l in libdrm libva libva-drm; do
        implib "$prefix/lib/$l.so.2" "$prefix/lib/$l.a"
        rm -f "$prefix/lib/$l.so"*
        echo "Libs.private: -ldl" >> "$prefix/lib/pkgconfig/$l.pc"
    done
}

# The C++ libraries (x265, libvpl) need their runtime, linked in: Zig always links libc++ statically; llvm-mingw
# would link it as a DLL unless named by file. In place of what CMake wrote (Zig's cache, the DLL).
cxx_runtime() { # pkg-config name
    local lib=-lc++
    [ $os = windows ] && lib="-l:libc++.a -l:libunwind.a"
    sed -i '/^Libs.private:/d' "$prefix/lib/pkgconfig/$1.pc"
    echo "Libs.private: $lib" >> "$prefix/lib/pkgconfig/$1.pc"
}

build_libs() {
    local libs="zlib x264 x265 dav1d ffnvcodec amf libvpl"
    [ $os = linux ] && libs="$libs libdrm libva"
    for l in $libs; do
        built "$l" && continue
        echo "ffmpeg-build: $l"
        # Its output in a log of its own; the end of it shown when it fails.
        set +e
        (set -e; "lib_$l") > "$build/$l.log" 2>&1
        local status=$?
        set -e
        [ $status = 0 ] || { tail -40 "$build/$l.log"; echo "ffmpeg-build: $l failed ($build/$l.log)"; exit 1; }
        done_ "$l"
    done
}

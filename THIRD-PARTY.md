# Third-party software
Source Render Lab is GPL-3.0 ([LICENSE](LICENSE)). These are the other people's works it uses or ships with, and their licences.

## Shipped in the downloads
| What | Where in the download | Licence |
|---|---|---|
| FFmpeg 8.1, our own GPL build (`release/ffmpeg-build.sh`, `docs/release.md`) | `ffmpeg/` | GPL-3.0 as built; `ffmpeg/LICENSE.txt`. Source: ffmpeg.org |
| Built into it: x264, x265 | `ffmpeg/` | GPL-2.0 or later. Source: code.videolan.org/videolan/x264, github.com/Multicorewareinc/x265 |
| Built into it: dav1d, zlib | `ffmpeg/` | BSD-2-Clause; zlib licence. Source: code.videolan.org/videolan/dav1d, github.com/madler/zlib |
| Built into it: nv-codec-headers, AMF headers, libvpl | `ffmpeg/` | MIT. Source: github.com/FFmpeg/nv-codec-headers, github.com/GPUOpen-LibrariesAndSDKs/AMF, github.com/intel/libvpl |
| Built into it (Linux): stand-ins for libva and libdrm made by Implib.so | `ffmpeg/lib/` | MIT. Source: github.com/yugr/Implib.so, github.com/intel/libva, gitlab.freedesktop.org/mesa/drm |
| DXVK 2.6.2 (Windows download): its `dxgi.dll` and `d3d11.dll`, loaded into Momentum Mod | `dxvk/` | zlib/libpng licence; `dxvk/LICENSE`. Source: github.com/doitsujin/dxvk |
| Metamod:Source 1.12 | `css/cstrike/addons/metamod/` | zlib/libpng licence; source: github.com/alliedmodders/metamod-source |
| SourceMod 1.12 | `css/cstrike/addons/sourcemod/` | GPL-3.0 with the SourceMod exception; `addons/sourcemod/LICENSE.txt`, `GPLv3.txt`. Source: github.com/alliedmodders/sourcemod |

## In this repository
| What | Where | Licence |
|---|---|---|
| DejaVu Sans and DejaVu Sans Mono | `app/fonts/` | DejaVu fonts licence (Bitstream Vera), `app/fonts/DejaVu-LICENSE.txt` |
| Play | `runner/fonts/` | SIL Open Font License 1.1, `runner/fonts/OFL.txt` |

## Used when building
- **FFmpeg for Windows development** (`win-tools/ffmpeg/`, `docs/windows.md`): BtbN's GPL build (github.com/FFmpeg-Builds/FFmpeg-Builds), GPL-3.0.
- **Zig, llvm-mingw, LLVM, nasm, CMake, Meson and Ninja** build the downloads' programs and ffmpeg, under their own licences.
- **Rust crates** listed in `Cargo.lock`, under their own licences (mostly MIT or Apache-2.0; `cargo license` lists them).
- **Slint** (the app's UI toolkit), under its GPL-3.0 option.
- **hl2sdk** (Valve's Source SDK headers, from github.com/alliedmodders/hl2sdk) and the Metamod:Source source, to build the srl_tickrate plugin; under the Source SDK licence and zlib/libpng.
- **Microsoft's C runtime and Windows SDK** through cargo-xwin, for the Windows build (Microsoft's licence).

The games themselves (Counter-Strike: Source, Team Fortress 2, Day of Defeat: Source, Half-Life 2: Deathmatch, Momentum Mod) are never shipped: renders use the copy installed on your machine.

# Third-party software
Source Render Lab is GPL-3.0 ([LICENSE](LICENSE)). These are the other people's works it uses or ships with, and their licences.

## Shipped in the Windows download
| What | Where in the download | Licence |
|---|---|---|
| FFmpeg (a GPL build with NVENC, by BtbN) | `ffmpeg/` in the downloads, `win-tools/ffmpeg/` | GPL-3.0; `ffmpeg/LICENSE.txt`. Source: ffmpeg.org and github.com/FFmpeg-Builds/FFmpeg-Builds |
| Metamod:Source 1.12 | `css/cstrike/addons/metamod/` | zlib/libpng licence; source: github.com/alliedmodders/metamod-source |
| SourceMod 1.12 | `css/cstrike/addons/sourcemod/` | GPL-3.0 with the SourceMod exception; `addons/sourcemod/LICENSE.txt`, `GPLv3.txt`. Source: github.com/alliedmodders/sourcemod |

## In this repository
| What | Where | Licence |
|---|---|---|
| DejaVu Sans and DejaVu Sans Mono | `app/fonts/` | DejaVu fonts licence (Bitstream Vera), `app/fonts/DejaVu-LICENSE.txt` |
| Play | `runner/fonts/` | SIL Open Font License 1.1, `runner/fonts/OFL.txt` |

## Used when building
- **Rust crates** listed in `Cargo.lock`, under their own licences (mostly MIT or Apache-2.0; `cargo license` lists them).
- **Slint** (the app's UI toolkit), under its GPL-3.0 option.
- **hl2sdk** (Valve's Source SDK headers, from github.com/alliedmodders/hl2sdk) and the Metamod:Source source, to build the srl_tickrate plugin; under the Source SDK licence and zlib/libpng.
- **Microsoft's C runtime and Windows SDK** through cargo-xwin, for the Windows build (Microsoft's licence).

The games themselves (Counter-Strike: Source, Team Fortress 2, Day of Defeat: Source, Half-Life 2: Deathmatch, Momentum Mod) are never shipped: renders use the copy installed on your machine.

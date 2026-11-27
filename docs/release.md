# Release builds
How the Windows and Linux downloads are made on Linux, each a folder that runs as it is, and how nothing personal gets into the repository.

**Key files:** `release/windows-build.sh` and `release/linux-build.sh` (build), `release/windows-package.sh` and `release/linux-package.sh` (the folder, zipped), `release/privacy-scan.sh` and `release/hooks/pre-commit` (what must never be committed), `release/check-download.sh` (what must never ship).

## The downloads
Each is a folder named `source-render-lab`, the app at its top: `srl-render-app` (`.exe`), `srl-render`, `srl-edit` and the capture layer beside it, `clock/` (and `fastfiles/` on Linux), `capture/manifest/<os>/` (its `library_path` rewritten to the layer at the top), `ffmpeg/bin/` (BtbN's build with NVENC, VAAPI, QSV and AMF), the CS:S game folder (tracked config, that system's Metamod and SourceMod, `srl_tickrate`, `srl_replay.smx`), an empty `out/`, the readme, the guide and the licences. The programs find the folder from where they sit (the nearest folder up with `capture/manifest`), so it works anywhere; `SRL_LAB_DIR` still overrides. Linux libraries the game preloads go by name through `LD_LIBRARY_PATH` when their path has a space (`LD_PRELOAD` splits on spaces). The runner takes ffmpeg from `ffmpeg/bin` when it's there, else (Windows) `win-tools`, else `PATH`. A release carries `source-render-lab-windows.zip` and `source-render-lab-linux.tar.gz`; set `SRL_GITHUB_REPO=owner/name` for both builds, so the update notice knows where releases are (without it the app never checks). Both builds swap the build machine's folders (the Rust cache, the project, the build folder) for `/cargo`, `/srl` and `/build` in the programs' recorded source paths (`--remap-path-prefix`, `-ffile-prefix-map`),; Windows programs name their `.pdb` alone (`/PDBALTPATH`), and nothing in the code holds the folder it was built in. Archives carry no owner names (`tar --owner=0 --numeric-owner`, `zip -X`). Each package script ends with `release/check-download.sh`, which unpacks the download and fails on any file, programs included, holding the home folder, user or machine name, the project's or build folder's path, git's e-mail or a private term (short ones as words and folder names, since they turn up in programs' bytes by chance), and on owner names in the archive; the repository's address (`SRL_GITHUB_REPO`) is allowed, and other builders' paths in bundled ffmpeg, Metamod and SourceMod are only listed.

## Windows, built on Linux
Everything big lives in one folder, `SRL_WIN_BUILD` (about 1.6 GB; put it on a roomy disk). Its path must have no space in it: cargo-xwin passes it in rustflags, which split on spaces (a link elsewhere doesn't help; it follows links).
- `llvm/`: clang, clang-cl, lld and clang's headers from LLVM 19.1.7's Linux release (`LLVM-<v>-Linux-X64.tar.xz` on llvm-project's GitHub; only `bin/{clang*,lld*,llvm-ar,llvm-lib,llvm-rc,llvm-mt}` and `lib/clang`). No sudo, nothing on the system disk.
- `tools/bin/cargo-xwin` (`cargo install --locked --root <SRL_WIN_BUILD>/tools cargo-xwin`).
- `xwin/`: Microsoft's C runtime and Windows SDK, downloaded by cargo-xwin on the first build (`XWIN_ACCEPT_LICENSE=1` accepts Microsoft's licence; read it first).
- `dl/ffmpeg/`: BtbN's `ffmpeg-n8.1-latest-win64-gpl-8.1.zip`, checked against its `checksums.sha256`.
- `SRL_WIN_BUILD=<folder> release/windows-build.sh`: the Rust workspace for `x86_64-pc-windows-msvc` with the C runtime inside (`+crt-static`: no VCRUNTIME140.dll needed), then `srl_clock.dll` and `srl_tickrate.dll` (CS:S) with clang-cl, as the MSVC scripts in `clock/` and `tickrate/` do. clang needs `-D__restrict=` for the SDK's `bitbuf.h`. About 7 minutes.
- `SRL_WIN_BUILD=<folder> release/windows-package.sh out/source-render-lab-windows.zip`. `--test` adds a test round's files (local) for checking a build on a Windows PC that has no git or Rust.

## Linux, for older systems
Built against glibc 2.31 (desktop Linux from about 2020 on), whatever the build machine has; `linux-build.sh` refuses if anything needs newer. One folder, `SRL_LINUX_BUILD` (about 1 GB):
- `tools/zig/`: Zig 0.14.1 (`zig-x86_64-linux-0.14.1.tar.xz` from ziglang.org, checked against its `index.json`), the C and C++ compiler and linker for the old glibc; `tools/bin/cargo-zigbuild` (`cargo install --locked --root <SRL_LINUX_BUILD>/tools cargo-zigbuild`) for Rust.
- `dl/ffmpeg/`: BtbN's `ffmpeg-n8.1-latest-linux64-gpl-8.1.tar.xz`, checked against its `checksums.sha256` (needs glibc 2.28, nothing else).
- `SRL_LINUX_BUILD=<folder> release/linux-build.sh`: the Rust workspace (`cargo zigbuild`, target `x86_64-unknown-linux-gnu.2.31`, its own target folder), then the clock, fast files and `srl_tickrate.so` (CS:S) through their build scripts with Zig as `CC`/`CXX` into `game/` (`SRL_BUILD_OUT`; the plugin carries its C++ library inside). The project's own builds are left alone.
- `SRL_LINUX_BUILD=<folder> release/linux-package.sh out/source-render-lab-linux.tar.gz`: the programs without their line tables (`strip --strip-debug`). Needs the game folder set up as in `building.md` (Metamod, SourceMod, `srl_replay.smx`). Checked by unpacking it into a folder whose path has a space and rendering with its own `srl-render`.

## Nothing personal in the repository
Everything committed is public. Personal test files stay untracked where they are used (`.gitignore`: your own `jobs/`, `reference/`, `docs/plans/`, the Windows test round notes).
- `release/privacy-scan.sh` fails on home and drive paths, e-mail addresses, Steam IDs, private IP addresses, hardware names and images other than the branding, and on the terms in `release/private-terms.txt` (untracked; one a line: names, user names, machine names). `--tree` scans what git would commit (`./check.sh` runs it), `--staged` the staged files, or give it a folder.
- `release/hooks/pre-commit` runs it on every commit: `git config core.hooksPath release/hooks`, once per clone.

## Not yet
- Building releases on GitHub from version tags; a first-run check (Steam, the game, a Vulkan driver) that says in plain words what's missing.

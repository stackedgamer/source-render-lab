# Release builds
How the Windows programs are made on Linux and put into a folder that runs as it is, and how nothing personal gets into the repository.

**Key files:** `release/windows-build.sh` (builds), `release/windows-package.sh` (the folder and zip), `release/privacy-scan.sh` and `release/hooks/pre-commit` (what must never be committed).

## The build machine (Linux, once)
Everything big lives in one folder, `SRL_WIN_BUILD` (about 1.6 GB; put it on a roomy disk). Its path must have no space in it: cargo-xwin passes it in rustflags, which split on spaces (a link elsewhere doesn't help; it follows links).
- `llvm/`: clang, clang-cl, lld and clang's headers from LLVM 19.1.7's Linux release (`LLVM-<v>-Linux-X64.tar.xz` on llvm-project's GitHub; only `bin/{clang*,lld*,llvm-ar,llvm-lib,llvm-rc,llvm-mt}` and `lib/clang`). No sudo, nothing on the system disk.
- `tools/bin/cargo-xwin` (`cargo install --locked --root <SRL_WIN_BUILD>/tools cargo-xwin`).
- `xwin/`: Microsoft's C runtime and Windows SDK, downloaded by cargo-xwin on the first build (`XWIN_ACCEPT_LICENSE=1` accepts Microsoft's licence; read it first).
- `dl/ffmpeg/`: a Windows ffmpeg with NVENC (BtbN's `ffmpeg-n8.1-latest-win64-gpl-8.1.zip`, checked against its `checksums.sha256`).

## Building and packaging
- `SRL_WIN_BUILD=<folder> release/windows-build.sh`: the Rust workspace for `x86_64-pc-windows-msvc` with the C runtime inside (`+crt-static`: no VCRUNTIME140.dll needed), then `srl_clock.dll` and `srl_tickrate.dll` (CS:S) with clang-cl, as the MSVC scripts in `clock/` and `tickrate/` do. clang needs `-D__restrict=` for the SDK's `bitbuf.h`. About 7 minutes. Set `SRL_GITHUB_REPO=owner/name` for a release build, so the app's update notice knows where releases are; without it the app never checks.
- `SRL_WIN_BUILD=<folder> release/windows-package.sh out/source-render-lab-windows.zip`: the programs where the runner looks for them (`target/release/`, `clock/`, `capture/manifest/windows/`, `win-tools/ffmpeg/bin/`), the game folder (tracked config, Metamod and SourceMod without Linux files, `srl_tickrate.dll`, `srl_replay.smx`), an empty `out/`, the readme, the guide and the licences. `--test` adds a test round's files for checking a build on a Windows PC that has no git or Rust.
- The programs find the folder from where they sit (the folder above `target/release` that has `capture/manifest`), so the unzipped folder works anywhere; `SRL_LAB_DIR` still overrides.

## Nothing personal in the repository
Everything committed is public. Personal test files stay untracked where they are used (`.gitignore`: your own `jobs/`, `reference/`, `docs/plans/`, the Windows test round notes).
- `release/privacy-scan.sh` fails on home and drive paths, e-mail addresses, Steam IDs, private IP addresses, hardware names and images other than the branding, and on the terms in `release/private-terms.txt` (untracked; one a line: names, user names, machine names). `--tree` scans what git would commit (`./check.sh` runs it), `--staged` the staged files, or give it a folder.
- `release/hooks/pre-commit` runs it on every commit: `git config core.hooksPath release/hooks`, once per clone.

## Not yet
- Building releases on GitHub from version tags, and an installer or first-run check.

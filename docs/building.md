# Building from source
Everything builds on Linux, including the Windows programs (`release.md`). The app, the runner, the editor and the capture layer are one Rust workspace; the game-side parts (the clock, the fast-files helper, the tickrate and replay plugins) have a build script each.

## What you need (Linux)
- Rust (stable, through rustup), gcc and g++, and `libasound2-dev` (the editor's sound; Debian and Ubuntu name it so).
- ffmpeg and ffprobe on `PATH`.
- Steam, with CS:S (or Momentum Mod, TF2) installed.
- For the tickrate plugin: the Metamod:Source 1.12 source and the game's SDK headers, as shallow clones in `downloads/sdk/`:
  ```bash
  git clone --depth 1 -b 1.12-dev https://github.com/alliedmodders/metamod-source downloads/sdk/metamod-source
  git clone --depth 1 -b css https://github.com/alliedmodders/hl2sdk downloads/sdk/hl2sdk-css
  git clone --depth 1 -b tf2 https://github.com/alliedmodders/hl2sdk downloads/sdk/hl2sdk-tf2
  ```

## 1. The programs
```bash
cargo build --release
```
This gives `target/release/srl-render-app` (the app), `srl-render` (the runner's command line), `srl-edit` (the editor's export) and `libsrl_capture_layer.so` (the capture layer the game loads).

## 2. The game folder (CS:S)
Renders run from `css/cstrike`, a game folder of the project's own. Only its config is in git; the add-ons go in once:
1. Metamod:Source 1.12 and SourceMod 1.12 for Linux, from alliedmods.net: unpack both archives into `css/cstrike/` (each holds an `addons/` folder). Then `git checkout css/cstrike/addons/metamod/metaplugins.ini`, since Metamod's archive brings its own copy.
2. Build the game-side parts:
   ```bash
   clock/build.sh
   fastfiles/build.sh
   replay-plugin/build.sh
   tickrate/build.sh css
   ```
   `replay-plugin/build.sh` uses SourceMod's compiler from step 1; `tickrate/build.sh` uses `downloads/sdk/`. For TF2, DoD:S and HL2DM: `tickrate/build.sh tf2` (`dods`, `hl2dm`) after setting up their folders the same way (`tf2/tf`, `dods/dod`, `hl2dm/hl2mp`).
3. Momentum Mod needs no add-ons: its folder (`momentum/momentum`) is ready as it is.

The runner links the two libraries Metamod asks for (`css/libs`) by itself on the first render.

## 3. Run
```bash
./target/release/srl-render-app
```
Or render from the command line: `./target/release/srl-render render <file> out/test.mkv`.

## Checking a change
`./check.sh` runs formatting, lints (warnings are errors), the tests, a Windows type-check (when `rustup target add x86_64-pc-windows-gnu` is installed), the C syntax of the clock and fast-files helper, and the docs' size budget. Run it before sending a change, then render something and look at it: a change is done when the video is right, not only when the check passes.

## Windows
Windows programs are built on Linux with cargo-xwin and clang-cl, and packaged into a folder that runs as it is: `release.md`. Building on Windows itself with MSVC also works (`windows.md`).

# Windows
What differs on Windows and how to build there. On Windows 11 with an NVIDIA card, renders match Linux (camera, movement and world), sound in sync, repeatable.

**Key files:** `capture/manifest/windows/`, `capture/src/win.rs`, `clock/srl_clock_win.h` + `clock/build-windows.sh`, `tickrate/build-windows.sh`, the `cfg!(windows)` branches in `runner/src/game/` (`install.rs`, `launch.rs`, `video.rs`, `video_registry.rs`) and `runner/src/bin/srl-render/main.rs`.

## Setup (portable, nothing installed system-wide)
`win-tools\` next to the project holds Rust (rustup with homes inside the folder), the MSVC 14.44 compiler and Windows SDK unpacked by `portable-msvc.py`, ffmpeg, a Python venv with numpy, SourceMod's compiler, the hl2sdk/metamod sources. In Git Bash, `source win-tools/env.sh` puts them first in PATH. Deleting the folder removes them. Also delete `target\` if done.

## Differences
- **Renderer:** `-vulkan` loads `shaderapivk.dll`, which loads DXVK 2.3. The layer is registered for the game's process only (`VK_ADD_LAYER_PATH`).
- **Metamod:** the engine looks in `bin/x64/` (Metamod ships `win64/`: copied), and Metamod's 64-bit loader looks for `server.dll` in `<gamebin>/`, so `gameinfo.txt` has `gamebin cstrike/bin/x64` too (without it the game crashes). No `css/libs` needed.
- **No layers the system adds:** `VK_LOADER_LAYERS_DISABLE=~implicit~` for the game, so Steam's overlay layer can't draw its notices into the recorded frames (it did in Momentum).
- **Clock:** no `LD_PRELOAD`; the layer loads `srl_clock.dll` at `vkCreateInstance` (only when recording, so only with `-insecure`), which redirects tier0's imports and exports. The frame hook is `IShaderDevice::Present` (slot 9 of "ShaderDevice001").
- **srl_tickrate:** same readback slots as Linux (98, 101). GetTickInterval's vtable slot (10, MSVC's layout) is written directly, not through SourceHook: SourceHook reads slots from the compiler's call thunks and knows only MSVC's, so with the clang-cl build (Linux-built zips) a normal hook was never added (66.6 tick), and a manual hook put a stray pointer in the game's table, which killed the game a few seconds in whenever `-tickrate` was given (2026-11-26 tests). The plugin checks its own answer and says FAILED if the game still reports the old tick. Threaded drawing's SwapBuffers is slot 40 as on Linux (checked 2026-12-03: the clock ends frames on the main thread, the video matches one without it within run-to-run noise; edibles 10 s records in 7.5 s against 7.85 s, a smaller gain than Linux's on this machine).
- **Camera keys, slow motion, the viewfinder** (proven 2026-11-24): the same clock code as Linux. What differs: four engine vtable slots (MSVC gives a virtual destructor one slot, GCC two: `clock/srl_clock_slots.h`, worked out from the SDK headers, worked out without Windows game files), the engine found through `engine.dll`, the time the preview is measured on (`QueryPerformanceCounter` on both sides), and flying from the game window's messages (right button, raw mouse input if the game asked for it, else the cursor held in the middle; keys by hardware scan code). The app and clock talk over UDP on 127.0.0.1 on both systems. The layer loads the clock for the viewfinder too (`SRL_CLOCK_LIVE`, `-insecure` only).
- **Video settings** (MSAA, HDR, detail) live in the registry, in a key named after our game folder's full path (the player's game has its own); each launch writes the render's values there (`game-folder.md`), so the picture matches Linux.

## The runner and the app
Checked with the Windows build made on Linux (`release.md`, `hevc_nvenc`): replays, demos, job files, Ctrl+C, the app, the editor and its playback sound, camera keys with slow motion and the viewfinder all work, and Steam's CS:S folder is left exactly as before. Against SVR (release 48) on hyperion 60 s, 1080p60, 64 samples at 0.25: 48 s against 124 s whole run with each one's default encoding; 91 s against 140 s recording with the same x264 (SVR without AA; render-lab's MSAA didn't reach the game on Windows then, so neither had AA). What is done from Linux:
- `./check.sh` type-checks and lints the whole workspace for Windows (`x86_64-pc-windows-gnu`, only when that rustup target is installed; gcc stands in for ring's C, never linked). Nothing is linked by this check; real Windows builds come from `release/windows-build.sh` or MSVC on Windows.
- Same as the Python runner: the install from Steam's registry and library folders, `tasklist` for a running game, win-tools' ffmpeg, the game started directly with `-vulkan`, `SRL_CLEAN_INSTALL` on.
- Closing: rcon `quit`, as on Linux. Asking a demo to end is a window close (`taskkill /PID`); forcing is `taskkill /F /T`, so the layer's ffmpeg goes too. Ctrl+C in `srl-render` stops the render and closes the game (the game runs in its own process group, so it doesn't get the Ctrl+C itself).
- Paths: the project folder, added files and the editor's media are resolved without Windows' `\\?\` prefix (`session::full_path`), since they go to `-game`, the Vulkan loader and ffmpeg.
- The app's release build is a window program (`windows_subsystem`): no console window, and the console programs it starts (ffmpeg, ffprobe, reg, tasklist, taskkill) get none either (`runner/src/child.rs`: `CREATE_NO_WINDOW` when the process has no console; `srl-render` in a console shares it as before). Its output (and `SRL_APP_TEST`'s) goes to a file when redirected (`2> out/app.log`); a debug build keeps the console. The editor's "saved at" time is local time (chrono).
- The app keeps its saved state in `%APPDATA%\srl-render\`.

Playback sound goes through WASAPI (cpal; nothing to install).

### TF2 on Windows (prepared, untested)
1. Setup: TF2 installed by Steam; `tf2/tf` from this project (`gameinfo.txt` and `cfg/` are tracked); Metamod:Source 1.12's Windows package: its `addons/metamod/bin/win64/` copied to `tf2/tf/addons/metamod/bin/x64/` (as for CS:S); `tickrate/build-windows.sh tf2` (needs `win-tools/src/hl2sdk-tf2`). A render without these stops and names the missing file.
2. `srl-render render <a TF2 demo> out/tf2.mkv <start tick> <end tick>`: TF2 opens, the log shows `[srl_tickrate] movie frame readback off` and `the game presents with IShaderDevice::Present`, the video moves like the Linux one.
3. The same with a SourceTV demo and a `"player"` to follow: first person, the weapon shown with `viewmodel` on.

### Momentum on Windows
- Momentum draws with D3D11 itself and ships no DXVK. The runner makes `momentum/install`, a mirror of its install: `bin/win64` hard-linked file by file (copied on another drive; redone where the install changed), the other folders junctions into it, plus DXVK 2.6.2's `dxgi.dll` and `d3d11.dll` (the download's `dxvk/`, the version Momentum ships on Linux). Started from there, Windows loads DXVK beside the program instead of its own D3D11, and the game draws through Vulkan, where the layer records; the layer loads the clock as for CS:S. Nothing is written into the install (the game's own crash-report files there are removed, `SRL_CLEAN_INSTALL`).
- Loading DXVK into the game instead (started suspended, `LoadLibraryW` on a thread made in it) worked, but Defender quarantined `srl-render.exe` as `Behavior:Win32/DefenseEvasion.A!ml` (2026-12-02): nothing may write into or start threads in another process.
- Its sound: started with `-directsound`, it plays through DirectSound, whose play cursor the clock moves in game time (`game-hooks.md`); XAudio2's own thread takes sound in real time. Beeps land 156 ms (engine time) after their frame, within 1.5 ms, which the wav leaves out.
- The player's notices (playtest, anti-cheat, consent) are answered once by starting Momentum from Steam and quitting from its menu: `panorama_storage.db` is copied in before each launch.

## Open
- TF2's start time on Windows is unmeasured. Linux's `fast_files` (`game-hooks.md`) saves the driver round trips of an NTFS disk under Linux, which Windows doesn't have; if TF2 takes much over a minute to reach the map there, look again.
- The frame after the long frame costs 3.1 ms (Linux 1.2-1.5): why Windows isn't faster.
- AMD AMF and Intel Quick Sync settings are unmeasured (not yet tried).
